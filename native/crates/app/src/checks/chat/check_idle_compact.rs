//! Idle compaction (`NOTOLIBRA_CHAT_TEST=idlecompact`; docs/native-chat.md,
//! October 28, 2026; T3 Code's idle compaction), with the fakes and the
//! hub's sweep given a later time instead of waiting:
//!
//! - Settings → Chat's "Compact idle chats" read from the vault's settings;
//! - a Claude chat over 200k tokens whose reply wrote an hour-long cache
//!   compacts by itself two minutes before it expires: "Compacting for 1s"
//!   at the timeline's end, the list not Working, Send not turned to Stop,
//!   no notification, then "Compacted before the cache expired";
//! - Enter during that compaction stops it and sends the message;
//! - a Codex chat compacts with `thread/compact/start` before its half-hour
//!   cache expires, off screen, and tells nothing;
//! - a stored chat idle for hours (as after a restart) doesn't compact by
//!   itself; it shows "Compact 240k" beside Send, which a click turns to
//!   Keep and back, and Enter compacts it first ("Compacting for", the
//!   message queued at the end), then sends.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
use chat_model::{CODEX_CACHE_MS, IDLE_LEAD_MS, IdleCompaction};
#[allow(unused_imports)]
use gpui_kit::*;

/// A Claude chat stored two hours ago with 240k tokens in context, and its fake session.
pub const IDLE_CHAT: &str = "1d1ec000-0000-4000-8000-000000000001";

pub fn idle_thread(vault: &str) -> ThreadRecord {
    let at = now() - 2 * 3_600_000;
    let session = "idle-session";
    let sessions = scratch_dir().join("claude-sessions");
    let _ = std::fs::create_dir_all(&sessions);
    let _ = std::fs::write(
        sessions.join(format!("{session}.json")),
        json!({ "turns": [{ "prompt": "Read everything in the garden.", "last": "idle-entry" }] }).to_string(),
    );
    let message = |id: &str, role: Role, text: &str, created_at: i64| {
        Arc::new(ChatMessage {
            id: id.into(),
            role,
            text: text.into(),
            created_at,
            turn_id: Some("idle-turn".into()),
            streaming: None,
            steer: None,
            context: None,
            workspace: None,
            images: None,
            files: None,
        })
    };
    let meta: ThreadMeta = serde_json::from_value(json!({ "id": IDLE_CHAT, "vault": vault, "title": "Garden survey", "createdAt": at - 60_000, "updatedAt": at,
        "settings": { "mode": "approval-required", "provider": "claude", "model": "claude-opus-5-5" }, "status": "idle", "linksMigrated": true, "providerThreadId": session,
        "usage": { "used": 240_000, "max": 1_000_000, "at": at } }))
    .unwrap();
    ThreadRecord {
        meta,
        messages: vec![
            message("idle-u", Role::User, "Read everything in the garden.", at - 60_000),
            message("assistant:idle-a", Role::Assistant, "Done: the garden holds many notes, all read.", at - 30_000),
        ],
        activities: Vec::new(),
        turns: vec![ChatTurn {
            id: "idle-turn".into(),
            started_at: at - 60_000,
            completed_at: Some(at),
            state: TurnState::Completed,
            error: None,
            kind: None,
            anchor: Some("idle-entry".into()),
        }],
    }
}

fn hub(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Entity<crate::chat::ChatHub> {
    cx.update(|cx| pane.read(cx).hub().clone())
}

fn sweep(pane: &Entity<ChatPane>, at: Millis, cx: &mut AsyncApp) -> Vec<String> {
    hub(pane, cx).update(cx, |hub, cx| hub.idle_sweep(at, cx))
}

fn state<R>(pane: &Entity<ChatPane>, id: &str, cx: &mut AsyncApp, f: impl FnOnce(&chat_model::ThreadState) -> R) -> Option<R> {
    cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(id).map(f))
}

fn posted(cx: &mut AsyncApp, chat: &str) -> Vec<String> {
    let organize = cx.update(|cx| crate::organize::Organize::get(cx));
    let recorder = cx.update(|cx| organize.read(cx).recorder.clone());
    recorder
        .map(|rec| rec.posted.lock().unwrap().iter().filter(|p| p.id == format!("chat:{chat}")).map(|p| p.title.clone()).collect())
        .unwrap_or_default()
}

fn rows(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Vec<String> {
    cx.update(|cx| pane.read(cx).row_kinds())
}

/// A new chat on `provider`, a reply leaving `context` tokens; returns its id.
async fn chat_with(r: &mut Run, pane: &Entity<ChatPane>, provider: ProviderId, context: i64, cx: &mut AsyncApp) -> String {
    let model = if provider == ProviderId::Claude { "claude-opus-5-5" } else { "fake-model" };
    pane.update(cx, |pane, cx| {
        pane.open_thread(None, cx);
        pane.configure_for_test(SettingsPatch { provider: Some(provider), model: Some(Some(model.into())), ..Default::default() }, cx);
    });
    r.d.frames(100, cx).await;
    r.send(pane, &format!("Plan the garden CONTEXT={context}"), cx).await;
    r.d.until(10000, cx, |cx| {
        r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.usage.as_ref().is_some_and(|u| u.used == context))
    })
    .await;
    r.record(pane, cx).map(|t| t.meta.id).unwrap_or_default()
}

pub async fn idle_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // These steps queue with Enter (Settings → Chat, "While a reply runs, send": Queue; the default steers).
    let _ = cx.update(|cx| crate::appearance::save("chatFollowUp", note_model::settings::SettingValue::Id("queue"), cx));
    // SAFETY: before the sessions these steps start; the fakes read them as they launch.
    unsafe {
        std::env::set_var("FAKE_CLAUDE_COMPACT_MS", "3000");
        std::env::set_var("FAKE_CODEX_COMPACT_MS", "3000");
    }
    let settings_file = r.vault.join(".second-brain/settings.md");
    let _ = std::fs::create_dir_all(r.vault.join(".second-brain"));
    let _ = std::fs::write(&settings_file, "---\nchatIdleCompaction: beforeCacheExpires\n---\n");
    let mode = crate::chat::idle_compact::mode(&r.vault);
    // The row, its choices and default (When you return), and the vault's value.
    let row = |settings: &note_model::settings::Settings| {
        crate::settings_dialog::rows(settings, None, crate::keymap::Mode::Regular, crate::keymap::Mode::Regular)
            .into_iter()
            .find(|row| row.id == "chatIdleCompaction")
            .and_then(|row| match row.control {
                crate::settings_dialog::Control::Select { options, current, .. } => {
                    Some((options.iter().map(|(id, _)| *id).collect::<Vec<_>>(), current))
                }
                _ => None,
            })
    };
    let default = row(&note_model::settings::Settings::default());
    let read = note_model::settings::read_settings(&std::fs::read_to_string(&settings_file).unwrap_or_default()).ok();
    let chosen = read.as_ref().and_then(row).map(|(_, current)| current);
    r.d.ok(
        "Settings → Chat's “Compact idle chats”: When you return (default), Before the cache expires, Never; the vault's choice is read",
        default == Some((vec!["onReturn", "beforeCacheExpires", "off"], "onReturn"))
            && chosen == Some("beforeCacheExpires")
            && mode == IdleCompaction::BeforeCacheExpires,
        format!("{default:?} {chosen:?} {mode:?}"),
    );

    // ---- a stored chat idle for hours: nothing at launch ----
    sweep(pane, now(), cx);
    let stored = cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().iter().any(|s| s.id == IDLE_CHAT));
    pane.update(cx, |pane, cx| pane.open_thread(Some(IDLE_CHAT.into()), cx));
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some()).await;
    let due = sweep(pane, now() + 10 * 3_600_000, cx);
    let window = state(pane, IDLE_CHAT, cx, |s| s.prompt_cache).flatten();
    r.d.ok(
        "a chat stored hours ago (as after a restart) never compacts by itself: its cache is long gone",
        stored && due.is_empty() && window.is_none(),
        format!("{due:?} {window:?}"),
    );

    // ---- Claude: quietly, two minutes before its hour-long cache expires ----
    let claude = chat_with(r, pane, ProviderId::Claude, 250_000, cx).await;
    let cache = state(pane, &claude, cx, |s| s.prompt_cache).flatten();
    let next = cx.update(|cx| pane.read(cx).hub().read(cx).service.next_idle_compaction(now()));
    r.d.ok(
        "a Claude reply over 200k tokens wrote an hour-long cache; it compacts 2 minutes before it expires",
        cache.is_some_and(|(end, ttl)| ttl == 3_600_000 && next == Some(end - IDLE_LEAD_MS)),
        format!("{cache:?} {next:?}"),
    );
    let end = cache.map(|c| c.0).unwrap_or_default();
    let early = sweep(pane, end - IDLE_LEAD_MS - 60_000, cx);
    let kept = !cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().unloadable(&claude));
    r.d.ok("not before then, and it stays in memory to compact", early.is_empty() && kept, format!("{early:?}"));
    let before = posted(cx, &claude);
    let due = sweep(pane, end - IDLE_LEAD_MS, cx);
    let started =
        r.d.until(5000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| t.running_turn().is_some_and(|turn| turn.kind == Some(TurnKind::CacheCompaction)))
        })
        .await
        .is_some();
    r.d.frames(1200, cx).await;
    let label = cx.update(|cx| pane.read(cx).working_label(cx));
    let kinds = rows(pane, cx);
    let summary = state(pane, &claude, cx, |s| s.summary());
    let quiet = cx.update(|cx| pane.read(cx).quiet_compaction(cx));
    r.d.ok(
        "it runs quietly: “Compacting for 1s” at the timeline's end, the list not Working, Send not Stop",
        due == [claude.clone()]
            && started
            && label.as_deref().is_some_and(|l| l.starts_with("Compacting for"))
            && kinds.last().map(String::as_str) == Some("working")
            && summary.as_ref().is_some_and(|s| s.status == ThreadStatus::Idle && s.running_since.is_none())
            && quiet,
        format!("{due:?} {label:?} {kinds:?} {:?}", summary.map(|s| s.status)),
    );
    r.d.shot("idle-compacting", r.bounds(pane, cx), cx).await;
    let done =
        r.d.until(8000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy()
                    && t.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.status == ActivityStatus::Completed)
            })
        })
        .await
        .is_some();
    r.d.frames(200, cx).await;
    let kinds = rows(pane, cx);
    let told = posted(cx, &claude);
    r.d.ok(
        "then a divider, “Compacted before the cache expired”, and no notification",
        done && kinds.last().map(String::as_str) == Some("compaction") && told == before,
        format!("{kinds:?} {told:?}"),
    );
    r.d.shot("idle-compacted", r.bounds(pane, cx), cx).await;
    let again = sweep(pane, end - 60_000, cx);
    r.d.ok("never a compaction after a compaction", again.is_empty(), format!("{again:?}"));

    // ---- Enter during the quiet compaction stops it and sends ----
    r.send(pane, "Back to it CONTEXT=260000", cx).await;
    r.d.until(10000, cx, |cx| {
        r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.meta.usage.as_ref().is_some_and(|u| u.used == 260_000))
    })
    .await;
    let end = state(pane, &claude, cx, |s| s.prompt_cache).flatten().map(|c| c.0).unwrap_or_default();
    sweep(pane, end - IDLE_LEAD_MS, cx);
    r.d.until(5000, cx, |cx| r.record(pane, cx).is_some_and(|t| t.running_turn().is_some_and(ChatTurn::is_compaction))).await;
    r.d.frames(300, cx).await;
    r.send(pane, "One more question", cx).await;
    let sent =
        r.d.until(10000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy()
                    && t.messages.last().is_some_and(|m| m.role == Role::Assistant && m.text.contains("One more question"))
            })
        })
        .await
        .is_some();
    let record = r.record(pane, cx);
    let skipped = record.as_ref().is_some_and(|t| {
        t.activities.iter().any(|a| a.kind == ActivityKind::Compaction && a.title == "Compaction skipped to send your message")
            && t.meta.queued.is_empty()
    });
    r.d.ok(
        "Enter during it stops the compaction and sends the message",
        sent && skipped && r.composer_text(pane, cx).is_empty(),
        format!("{sent} {skipped}"),
    );
    r.d.shot("idle-skipped", r.bounds(pane, cx), cx).await;

    // ---- Codex, off screen: thread/compact/start before its half-hour cache, nothing told ----
    let codex = chat_with(r, pane, ProviderId::Codex, 220_000, cx).await;
    let cache = state(pane, &codex, cx, |s| s.prompt_cache).flatten();
    pane.update(cx, |pane, cx| pane.open_thread(Some(claude.clone()), cx));
    r.d.frames(100, cx).await;
    let before = posted(cx, &codex);
    let end = cache.map(|c| c.0).unwrap_or_default();
    let due = sweep(pane, end - IDLE_LEAD_MS, cx);
    let compacted =
        r.d.until(10000, cx, |cx| {
            state(pane, &codex, cx, |s| {
                !s.record.meta.status.busy()
                    && s.record.turns.last().is_some_and(|t| t.kind == Some(TurnKind::CacheCompaction) && t.state == TurnState::Completed)
            })
            .unwrap_or(false)
        })
        .await
        .is_some();
    r.d.frames(300, cx).await;
    let asked = r.log().iter().any(|e| e["method"] == "thread/compact/start");
    let told = posted(cx, &codex);
    r.d.ok(
        "a Codex chat compacts with thread/compact/start 28 minutes after its reply, and nothing is told",
        cache.is_some_and(|(_, ttl)| ttl == CODEX_CACHE_MS) && due == [codex.clone()] && compacted && asked && told == before,
        format!("{cache:?} {due:?} {compacted} {asked} {told:?}"),
    );

    // ---- When you return: Compact 240k beside Send, then compacting before the message ----
    let _ = std::fs::write(&settings_file, "---\nchatIdleCompaction: onReturn\n---\n");
    sweep(pane, now(), cx);
    pane.update(cx, |pane, cx| pane.open_thread(Some(IDLE_CHAT.into()), cx));
    r.d.frames(300, cx).await;
    let offer = cx.update(|cx| pane.read(cx).return_compaction(cx));
    r.d.ok("a chat idle past its cache shows “Compact 240k” beside Send", offer == Some((240_000, false)), format!("{offer:?}"));
    r.d.shot("idle-return", r.bounds(pane, cx), cx).await;
    pane.update(cx, |pane, cx| pane.toggle_keep_history(cx));
    let keep = cx.update(|cx| pane.read(cx).return_compaction(cx));
    pane.update(cx, |pane, cx| pane.toggle_keep_history(cx));
    let back = cx.update(|cx| pane.read(cx).return_compaction(cx));
    r.d.ok(
        "a click keeps the full history (Keep 240k), another compacts first again",
        keep == Some((240_000, true)) && back == Some((240_000, false)),
        format!("{keep:?} {back:?}"),
    );
    r.send(pane, "Back from lunch", cx).await;
    let compacting =
        r.d.until(5000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| t.running_turn().is_some_and(|turn| turn.kind == Some(TurnKind::ReturnCompaction)))
        })
        .await
        .is_some();
    r.d.frames(1200, cx).await;
    let label = cx.update(|cx| pane.read(cx).working_label(cx));
    let queued = r.record(pane, cx).map(|t| t.meta.queued.iter().map(|q| q.text.clone()).collect::<Vec<_>>()).unwrap_or_default();
    let foot = cx.update(|cx| pane.read(cx).foot_shown());
    r.d.ok(
        "Enter compacts first (“Compacting for 1s”), the message queued at the timeline's end",
        compacting && label.as_deref().is_some_and(|l| l.starts_with("Compacting for")) && queued == ["Back from lunch"] && foot,
        format!("{label:?} {queued:?} {foot}"),
    );
    r.d.shot("idle-return-compacting", r.bounds(pane, cx), cx).await;
    let replied =
        r.d.until(12000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy() && t.messages.last().is_some_and(|m| m.role == Role::Assistant && m.text.contains("Back from lunch"))
            })
        })
        .await
        .is_some();
    let offer = cx.update(|cx| pane.read(cx).return_compaction(cx));
    r.d.ok("then the message goes, and the offer is gone", replied && offer.is_none(), format!("{replied} {offer:?}"));
    r.d.shot("idle-return-done", r.bounds(pane, cx), cx).await;
    let _ = std::fs::remove_file(&settings_file);
}
