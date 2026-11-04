//! Visuals in replies' hidden check (`NOTOLIBRA_CHAT_TEST=visuals`), with
//! the fake Codex calling the real app tools (`TOOL name {json}`):
//! `visual_format` gives the reference; `html_preview` draws a chart in
//! Plotly's shape and a slider figure and pictures them; `html_render`
//! refuses a page with a `<style>` and keeps a good one with the chat's
//! images; the timeline shows the visual as its own row, still in view once
//! the turn folds; Learn's view draws it there (both figures mounted, no
//! problems); its slider acts. Pictures: `native-chat-visual*.png`.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use gpui_kit::*;
#[allow(unused_imports)]
use chat_model::Role;
use std::path::PathBuf;

const VISUAL: &str = r##"<p>Training loss falls fast, then levels off.</p><figure id="fig-loss"><script>figure({ width: 640, height: 260 }, f => { f.plot([{ x: [1, 2, 3, 4, 5], y: [2.3, 1.1, 0.7, 0.55, 0.5], type: 'scatter', mode: 'lines+markers', name: 'train' }, { x: [1, 2, 3, 4, 5], y: [2.4, 1.4, 1.0, 0.95, 0.97], name: 'validation', line: { dash: 'dash', color: '#ff7f0e' } }], { xaxis: { title: { text: 'epoch' } }, yaxis: { title: 'loss' } }); });</script><figcaption>Loss by epoch.</figcaption></figure><figure id="fig-rate"><script>figure({ width: 640, height: 120 }, f => { const r = f.slider('learning rate', { min: 0.1, max: 1, step: 0.1, value: 0.3 }); return () => { f.rect(20, 40, 600 * r.value, 30, { fill: 'blue-soft', stroke: 'blue' }); f.readout(`rate = ${f.num(r.value)}`); }; });</script></figure><figure><svg viewBox="0 0 400 100" width="400"><rect x="10" y="20" width="120" height="50" rx="8" fill="#dbeafe" stroke="#2563eb"/><line x1="130" y1="45" x2="260" y2="45" stroke="#333" marker-end="url(#a)"/><text x="70" y="50" text-anchor="middle" fill="#111">input</text><text x="300" y="50" fill="#111">output</text></svg><figcaption>Written as SVG.</figcaption></figure><figure><pre class="mermaid">flowchart LR
  x[input] --> h[hidden] --> y[output]</pre><figcaption>Written as Mermaid.</figcaption></figure><figure><script>figure({ width: 400, height: 120 }, f => { f.graph({ nodes: [{ id: 'a', label: 'a', x: 70, y: 60 }, { id: 'm', op: '×', x: 200, y: 60 }, { id: 'b', label: 'b', x: 330, y: 60 }], edges: [{ source: 'a', target: 'm' }, { from: 'm', to: 'b', label: '2' }] }); });</script></figure>"##;

fn tool_json(name: &str, args: serde_json::Value) -> String {
    format!("TOOL {name} {args}")
}

fn outputs(record: &ThreadRecord) -> Vec<(String, ActivityStatus, String)> {
    record.activities.iter().map(|a| (a.title.clone(), a.status, a.output.clone().unwrap_or_default())).collect()
}

pub async fn visual_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    r.d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    r.d.frames(600, cx).await;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let chat = "c4a1e5a1-0000-4000-8000-000000000001";
    cx.update(|cx| hub.update(cx, |hub, cx| hub.command(Command::Create { id: chat.into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } }, cx)));
    pane.update(cx, |pane, cx| pane.open_thread(Some(chat.into()), cx));
    let prompt = [
        tool_json("visual_format", json!({})),
        tool_json("html_preview", json!({ "html": VISUAL, "title": "Loss" })),
        tool_json("html_render", json!({ "html": "<style>p{}</style><p>x</p>", "title": "Styled" })),
        tool_json("html_render", json!({ "html": VISUAL, "title": "Loss" })),
        "REPLY WITH The validation loss stops falling after epoch 3.".to_owned(),
    ]
    .join(" ");
    cx.update(|cx| hub.update(cx, |hub, cx| hub.command(Command::Send { thread: chat.into(), client_id: format!("{chat}-u1"), text: prompt, context: Vec::new(), workspace: None }, cx)));
    let idle = r.d.until(40_000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.status.busy() && t.messages.iter().filter(|m| m.role == Role::Assistant).count() >= 5)).await.is_some();
    let record = r.record(pane, cx);
    let steps = record.as_ref().map(outputs).unwrap_or_default();
    r.d.ok("the turn runs the four tool calls", idle && steps.len() >= 4, format!("{steps:?}"));
    let step = |i: usize| steps.get(i).cloned().unwrap_or((String::new(), ActivityStatus::Running, String::new()));
    let (_, format_status, format_text) = step(0);
    r.d.ok("visual_format gives the format's reference, with the chart APIs", format_status == ActivityStatus::Completed && format_text.contains("f.plot(data, layout)") && format_text.contains("## Text and layout"), format_text.chars().take(200).collect::<String>());
    let (_, preview_status, preview) = step(1);
    r.d.ok(
        "html_preview draws it as the chat will: its height, both figure programs and no problems",
        preview_status == ActivityStatus::Completed && preview.contains("Drawn as the chat will show it") && preview.contains("No problems") && preview.contains("slider"),
        &preview,
    );
    let (_, refused_status, refused) = step(2);
    r.d.ok("html_render refuses a page outside the format, saying what to fix", refused_status == ActivityStatus::Failed && refused.contains("<style>") && refused.contains("visual_format"), &refused);
    let (title, shown_status, shown) = step(3);
    let visual = chat_model::visuals::visual_id(&shown).map(str::to_owned);
    let file: Option<PathBuf> = visual.as_ref().and_then(|v| cx.update(|cx| crate::chat::chat_images_dir(&r.vault, chat, cx)).map(|d| d.join("visuals").join(format!("{v}.html"))));
    let kept = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    r.d.ok(
        "html_render keeps the page with the chat's images and answers with its marker",
        shown_status == ActivityStatus::Completed && title == "Showed Loss" && kept.starts_with("<!doctype html>") && kept.contains("<title>Loss</title>") && kept.contains("f.plot("),
        format!("{title} {shown:?} {file:?}"),
    );
    let Some(visual) = visual else {
        r.d.ok("the visual has an id", false, &shown);
        return;
    };
    // The turn folds; the visual stays above the reply.
    r.d.frames(600, cx).await;
    let kinds = cx.update(|cx| pane.read(cx).row_kinds());
    let at = kinds.iter().position(|k| *k == format!("visual:{visual}"));
    let reply = kinds.iter().rposition(|k| k == "assistant");
    let folded = kinds.iter().any(|k| k.starts_with("fold:Worked for") && !k.ends_with("(open)"));
    r.d.ok("the visual is its own row, in view once the turn folds, above the reply", folded && at.is_some() && reply.is_some_and(|r| at < Some(r)), format!("{kinds:?}"));
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    let drawn = r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).visual_for_test(&visual).is_some_and(|v| v.read(cx).inline_height() > 200.))).await.is_some();
    let view = cx.update(|cx| pane.read(cx).visual_for_test(&visual));
    let report = view.as_ref().and_then(|v| cx.update(|cx| crate::learn::explainer::agent::visual_report(v.read(cx))));
    let height = view.as_ref().map_or(0., |v| cx.update(|cx| v.read(cx).inline_height()));
    r.d.ok(
        "Learn's view draws it in the row: the chart, slider, SVG and graph programs, no problems",
        drawn && report.as_ref().is_some_and(|(figures, problems)| figures.len() == 4 && problems.is_empty() && !figures.iter().any(|f| f.contains("error"))),
        format!("{height} pt {report:?}"),
    );
    r.d.shot("visual", r.bounds(pane, cx), cx).await;
    // The slider acts, as a learner's drag would.
    let slider = report.as_ref().and_then(|(figures, _)| figures.iter().find(|f| f.contains("slider `"))).and_then(|f| f.split("slider `").nth(1)).and_then(|rest| rest.split('`').next()).map(str::to_owned);
    if let (Some(view), Some(slider)) = (&view, slider) {
        view.update(cx, |p, cx| p.explainer_event(1, json!({ "k": "input", "control": slider, "value": 0.8 }), cx));
        r.d.frames(300, cx).await;
        let after = cx.update(|cx| crate::learn::explainer::agent::visual_report(view.read(cx)));
        r.d.ok("its slider moves the figure and its readout", after.as_ref().is_some_and(|(figures, _)| figures.iter().any(|f| f.contains("rate = 0.8"))), format!("{after:?}"));
        r.d.shot("visual-acted", r.bounds(pane, cx), cx).await;
    }
}
