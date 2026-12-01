//! Antigravity in the chat (`NOTOLIBRA_CHAT_TEST=antigravity`; docs/native-chat.md,
//! D16), against `fake-agy` (`NOTOLIBRA_ANTIGRAVITY_PATH`, set only for
//! these steps, with `GEMINI_HOME` in the scratch folder): no check starts
//! the installed `agy` or reaches a Google account.
//!
//! - Antigravity is found with its models, `/` commands and skill;
//! - the model dropup's rail shows its models; choosing one starts a chat on
//!   it, whose thinking level reads High (agy's default);
//! - a message through real keys: the session starts with our instructions
//!   appended to agy's system prompt, a command asks above the composer and
//!   on its step, Allow once runs it, the reply streams in;
//! - a thinking level chosen in the traits reaches agy before the next prompt.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

fn log() -> Vec<serde_json::Value> {
    std::fs::read_to_string(scratch_dir().join("agy.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn requests(method: &str) -> Vec<serde_json::Value> {
    log().into_iter().filter(|e| e["method"] == method).map(|e| e["params"].clone()).collect()
}

pub async fn antigravity_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use chat_model::models;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let ready = r.d.until(8000, cx, |cx| cx.update(|cx| hub.read(cx).service.antigravity.state == ProviderState::Ready)).await.is_some();
    let status = cx.update(|cx| hub.read(cx).service.antigravity.clone());
    let ids: Vec<&str> = status.models.iter().map(|m| m.id.as_str()).collect();
    r.d.ok(
        "Antigravity is found and lists its models",
        ready && ids == ["gemini-4-neon", "gemini-3.8-flash", "claude-opus-5-5"] && status.version.as_deref() == Some("1.5.13"),
        format!("{:?} {ids:?} {:?}", status.state, status.message),
    );
    let neon = status.models.first();
    r.d.ok(
        "each model has agy's thinking levels, High by default",
        neon.is_some_and(|m| {
            m.efforts == ["low", "medium", "high", "xhigh"] && m.default_effort.as_deref() == Some("high") && m.is_default
        }),
        format!("{neon:?}"),
    );
    let commands: Vec<&str> = status.commands.iter().map(|c| c.name.as_str()).collect();
    r.d.ok("its `/` commands are agy's", commands == ["goal", "compact", "plan", "garden-skill"], format!("{commands:?}"));

    // ---- the dropup's rail ----
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    let picker = cx.update(|cx| pane.read(cx).picker.clone());
    {
        let pane = pane.clone();
        r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.toggle_picker(window, cx)));
    }
    r.d.frames(150, cx).await;
    picker.update(cx, |picker, cx| picker.show_section(Some(ProviderId::Antigravity), cx));
    r.d.frames(150, cx).await;
    let shown = cx.update(|cx| picker.read(cx).rows(cx).into_iter().map(|(p, m)| (p, m.id)).collect::<Vec<_>>());
    r.d.ok(
        "the rail shows Antigravity's models",
        shown.len() == 3 && shown.iter().all(|(p, _)| *p == ProviderId::Antigravity),
        format!("{shown:?}"),
    );
    r.d.shot("picker-antigravity", r.bounds(pane, cx), cx).await;
    picker.update(cx, |picker, cx| {
        picker.pick(0, cx);
        picker.close(cx);
    });
    r.d.frames(100, cx).await;
    let settings = cx.update(|cx| pane.read(cx).settings_for_test(cx));
    let label = models::traits_label(&models::traits(ProviderId::Antigravity, &settings, models::chosen(&settings, &status.models)));
    r.d.ok(
        "choosing one puts the chat on it, its thinking at High",
        settings.provider() == ProviderId::Antigravity && settings.model.as_deref() == Some("gemini-4-neon") && label == "High",
        format!("{settings:?} {label}"),
    );

    // ---- a message: the session, an approval, the reply ----
    r.send(pane, "Please run the garden listing", cx).await;
    // The chat's session (the status probe's has no instructions).
    let chat_session = || requests("session/new").into_iter().find(|p| p.get("_meta").is_some());
    let started = r.d.until(8000, cx, |_| chat_session().is_some()).await.is_some();
    let new = chat_session().unwrap_or_default();
    let appended = new.pointer("/_meta/antigravity/systemPrompt/append").and_then(|v| v.as_str()).unwrap_or("");
    let has_tools = new["mcpServers"].as_array().is_some_and(|s| s.iter().any(|m| m["type"] == "http" && m["name"] == "second-brain"));
    r.d.ok(
        "the session starts with our instructions in agy's system prompt and the app tools",
        started && appended.len() > 200 && has_tools,
        format!("{} chars of instructions, servers {}", appended.len(), new["mcpServers"]),
    );
    let asked = r.d.until(8000, cx, |cx| !r.approvals(pane, cx).is_empty()).await.is_some();
    let approval = r.approvals(pane, cx).first().cloned();
    r.d.ok(
        "a command asks above the composer",
        asked && approval.as_ref().is_some_and(|a| a.kind == ApprovalKind::Command && a.command.as_deref() == Some("ls Garden")),
        format!("{approval:?}"),
    );
    let inline = cx.update(|cx| pane.read(cx).inline_approval_for_test(cx));
    r.d.ok(
        "and on the step that asked",
        inline.is_some() && inline == approval.as_ref().and_then(|a| a.item.clone()),
        format!("{inline:?} for {:?}", approval.as_ref().map(|a| &a.item)),
    );
    r.d.shot("antigravity-approval", r.bounds(pane, cx), cx).await;
    if let Some(approval) = approval {
        pane.update(cx, |pane, cx| pane.respond(approval.request_id.clone(), ApprovalDecision::Accept, cx));
    }
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let record = r.record(pane, cx);
    let reply = record.as_ref().and_then(|t| t.messages.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.text.clone()));
    let command = record.as_ref().and_then(|t| t.activities.iter().find(|a| a.kind == ActivityKind::Command).cloned());
    r.d.ok(
        "Allow once runs it and the reply streams in",
        replied
            && reply.as_deref() == Some("Antigravity received “Please run the garden listing” on gemini-4-neon at high.")
            && command
                .as_ref()
                .is_some_and(|c| c.status == ActivityStatus::Completed && c.output.as_deref().is_some_and(|o| o.contains("Garden.md"))),
        format!("{reply:?} {command:?}"),
    );
    let thought = record.as_ref().is_some_and(|t| t.activities.iter().any(|a| a.kind == ActivityKind::Reasoning));
    let used = record.as_ref().and_then(|t| t.meta.usage.as_ref().map(|u| (u.used, u.max)));
    r.d.ok(
        "its thought and the context meter come through",
        thought && used == Some((14_000, Some(1_048_576))),
        format!("{thought} {used:?}"),
    );
    r.d.shot("antigravity", r.bounds(pane, cx), cx).await;

    // ---- a thinking level reaches agy before the next prompt ----
    pane.update(cx, |pane, cx| pane.configure_for_test(SettingsPatch { effort: Some(Some("low".into())), ..Default::default() }, cx));
    r.d.frames(50, cx).await;
    let sessions = requests("session/new").iter().filter(|p| p.get("_meta").is_some()).count();
    r.send(pane, "Once more", cx).await;
    let replied = r.idle_with(pane, 2, 8000, cx).await;
    let reply = r.record(pane, cx).and_then(|t| t.messages.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.text.clone()));
    let levels: Vec<String> = requests("session/set_config_option")
        .iter()
        .filter(|p| p["configId"] == "thought_level")
        .filter_map(|p| p["value"].as_str().map(str::to_owned))
        .collect();
    r.d.ok(
        "Low reaches agy in the same session before the next prompt",
        replied
            && reply.as_deref() == Some("Antigravity received “Once more” on gemini-4-neon at low.")
            && levels.last().map(String::as_str) == Some("low")
            && requests("session/new").iter().filter(|p| p.get("_meta").is_some()).count() == sessions,
        format!("{reply:?} {levels:?}"),
    );

    // ---- a visual through mcp_http: agy omits MCP output on tool_call_update, yet the visual shows ----
    r.send(pane, "Show a visual", cx).await;
    let replied = r.idle_with(pane, 3, 8000, cx).await;
    let record = r.record(pane, cx);
    let step = record.as_ref().and_then(|t| t.activities.iter().find(|a| a.title == "Showed BatchNorm visual").cloned());
    let visual = step.as_ref().and_then(|a| chat_model::visuals::of_activity(a)).map(str::to_owned);
    r.d.ok(
        "html_render runs unasked and recovers its visual marker from mcp_http",
        replied && step.as_ref().is_some_and(|a| a.status == ActivityStatus::Completed) && visual.is_some(),
        format!("{step:?}"),
    );
    if let Some(visual) = visual {
        r.d.frames(600, cx).await;
        pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
        let drawn = r
            .d
            .until(8000, cx, |cx| cx.update(|cx| pane.read(cx).visual_for_test(&visual).is_some_and(|v| v.read(cx).inline_height() > 100.)))
            .await
            .is_some();
        let kinds = cx.update(|cx| pane.read(cx).row_kinds());
        let at = kinds.iter().position(|k| *k == format!("visual:{visual}"));
        let reply_at = kinds.iter().rposition(|k| k == "assistant");
        let report = cx
            .update(|cx| pane.read(cx).visual_for_test(&visual))
            .and_then(|v| cx.update(|cx| crate::learn::explainer::agent::visual_report(v.read(cx))));
        r.d.ok(
            "the Antigravity visual renders inline above the reply with no problems",
            drawn
                && at.is_some()
                && reply_at.is_some_and(|r| at < Some(r))
                && report.as_ref().is_some_and(|(figures, problems)| figures.len() == 1 && problems.is_empty()),
            format!("{kinds:?} {report:?}"),
        );
        r.d.shot("antigravity-visual", r.bounds(pane, cx), cx).await;
    }
}
