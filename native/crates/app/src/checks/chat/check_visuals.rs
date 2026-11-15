//! Visuals in replies' hidden check (`NOTOLIBRA_CHAT_TEST=visuals`), with
//! the fake Codex calling the real app tools (`TOOL name {json}`):
//! `visual_format` gives the reference's core, one topic, two topics and,
//! for a name that isn't one, the list; `html_preview` gives layout advice
//! on a visual made wrong, film strips with `frames`, and draws a chart in
//! Plotly's shape and a slider figure and pictures them; `html_render`
//! refuses a page with a `<style>` and keeps two good ones with the chat's
//! images (the second with a 3D scene, a violin plot, a kit and a
//! timeline); the timeline shows each visual as its own row, still in view
//! once the turn folds; Learn's view draws them there (every figure
//! mounted, no problems, at their own height); a slider acts. Pictures:
//! `native-chat-visual*.png`.

use crate::checks::chat::check::*;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use std::path::PathBuf;

const VISUAL: &str = r##"<p>Training loss falls fast, then levels off.</p><figure id="fig-loss"><script>figure({ width: 640, height: 260 }, f => { f.plot([{ x: [1, 2, 3, 4, 5], y: [2.3, 1.1, 0.7, 0.55, 0.5], type: 'scatter', mode: 'lines+markers', name: 'train' }, { x: [1, 2, 3, 4, 5], y: [2.4, 1.4, 1.0, 0.95, 0.97], name: 'validation', line: { dash: 'dash', color: '#ff7f0e' } }], { xaxis: { title: { text: 'epoch' } }, yaxis: { title: 'loss' } }); });</script><figcaption>Loss by epoch.</figcaption></figure><figure id="fig-rate"><script>figure({ width: 640, height: 120 }, f => { const r = f.slider('learning rate', { min: 0.1, max: 1, step: 0.1, value: 0.3 }); return () => { f.rect(20, 40, 600 * r.value, 30, { fill: 'blue-soft', stroke: 'blue' }); f.readout(`rate = ${f.num(r.value)}`); }; });</script></figure><figure><svg viewBox="0 0 400 100" width="400"><rect x="10" y="20" width="120" height="50" rx="8" fill="#dbeafe" stroke="#2563eb"/><line x1="130" y1="45" x2="260" y2="45" stroke="#333" marker-end="url(#a)"/><text x="70" y="50" text-anchor="middle" fill="#111">input</text><text x="300" y="50" fill="#111">output</text><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#2563eb"/><stop offset="1" stop-color="#7c3aed"/></linearGradient><clipPath id="c"><rect x="290" y="60" width="90" height="30" rx="6"/></clipPath></defs><rect x="280" y="62" width="110" height="24" fill="url(#g)" clip-path="url(#c)"/><path d="M130,62 Q200,95 284,76" fill="none" stroke="#333" marker-end="url(#a)"/></svg><figcaption>Written as SVG.</figcaption></figure><figure><pre class="mermaid">flowchart LR
  x[input] --> h[hidden] --> y[output]</pre><figcaption>Written as Mermaid.</figcaption></figure><figure><script>figure({ width: 400, height: 120 }, f => { f.graph({ nodes: [{ id: 'a', label: 'a', x: 70, y: 60 }, { id: 'm', op: '×', x: 200, y: 60 }, { id: 'b', label: 'b', x: 330, y: 60 }], edges: [{ source: 'a', target: 'm' }, { from: 'm', to: 'b', label: '2' }] }); });</script></figure>"##;

/// A visual made wrong: its label runs past the drawing's right edge.
const FAULTY: &str = r##"<figure><script>figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80); f.text(560, 64, 'a label that runs off the edge'); });</script></figure>"##;

/// A visual of the wider library: a 3D scene that turns, a violin plot, a kit on a stepper, a timeline with a track.
const RICH: &str = r##"<p>Four kinds of picture.</p><figure id="fig-space"><script>figure({ width: 640, height: 300 }, f => { const { THREE, scene, camera } = f.three({ position: [4, 3, 5] }); const box = new THREE.Mesh(new THREE.BoxGeometry(2, 1, 0.5), new THREE.MeshStandardMaterial({ color: 'blue' })); scene.add(box, new THREE.GridHelper(6, 6)); f.orbit(camera); return () => { f.render(scene, camera); f.label3d([0, 0.9, 0], 'a box'); }; });</script><figcaption>A scene to turn.</figcaption></figure><figure id="fig-violin"><script>figure({ width: 640, height: 280 }, f => { const spread = k => Array.from({ length: 60 }, (_, i) => 50 + k * 10 + 14 * Math.sin(i * 1.7 + k) * Math.cos(i * 0.31)); f.plot([{ type: 'violin', name: 'before', y: spread(0), box: { visible: true } }, { type: 'violin', name: 'after', y: spread(2), box: { visible: true } }], { yaxis: { title: 'score' }, showlegend: false }); });</script><figcaption>Two distributions.</figcaption></figure><figure id="fig-search"><script>figure({ width: 640, height: 170, transition: 0.3 }, f => { const values = [2, 5, 8, 12, 16, 23, 38], steps = [{ lo: 0, mid: 3, hi: 6 }, { lo: 4, mid: 5, hi: 6 }], step = f.stepper(steps.length); return () => { const s = steps[step.value]; f.cells(values, { pointers: s, highlight: [s.mid] }); }; });</script><figcaption>A binary search.</figcaption></figure><figure id="fig-trip"><script>figure({ width: 640, height: 140 }, f => { const dot = { x: 60 }; const tl = f.timeline({ paused: true }); tl.to(dot, { x: 580, duration: 2, ease: 'power2.inOut' }); f.play('▶ Play', { timeline: tl, scrub: true }); return () => { f.line(60, 70, 580, 70, { stroke: 'line' }); f.circle(dot.x, 70, 12, { fill: 'orange', stroke: 'none' }); }; });</script><figcaption>A timeline.</figcaption></figure>"##;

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
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Create { id: chat.into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
                cx,
            )
        })
    });
    pane.update(cx, |pane, cx| pane.open_thread(Some(chat.into()), cx));
    let prompt = [
        tool_json("visual_format", json!({})),
        tool_json("html_preview", json!({ "html": VISUAL, "title": "Loss" })),
        tool_json("html_render", json!({ "html": "<style>p{}</style><p>x</p>", "title": "Styled" })),
        tool_json("html_render", json!({ "html": VISUAL, "title": "Loss" })),
        // The reference by topic; advice on a visual made wrong; film strips; a visual of the wider library.
        tool_json("visual_format", json!({ "topic": "charts" })),
        tool_json("visual_format", json!({ "topic": "interaction, layout" })),
        tool_json("visual_format", json!({ "topic": "fonts" })),
        tool_json("html_preview", json!({ "html": FAULTY })),
        tool_json("html_preview", json!({ "html": RICH, "title": "Kinds", "frames": [0, 0.5, 1] })),
        tool_json("html_render", json!({ "html": RICH, "title": "Kinds" })),
        "REPLY WITH The validation loss stops falling after epoch 3.".to_owned(),
    ]
    .join(" ");
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Send { thread: chat.into(), client_id: format!("{chat}-u1"), text: prompt, context: Vec::new(), workspace: None },
                cx,
            )
        })
    });
    let idle =
        r.d.until(120_000, cx, |cx| {
            r.record(pane, cx)
                .is_some_and(|t| !t.meta.status.busy() && t.messages.iter().filter(|m| m.role == Role::Assistant).count() >= 11)
        })
        .await
        .is_some();
    let record = r.record(pane, cx);
    let steps = record.as_ref().map(outputs).unwrap_or_default();
    r.d.ok(
        "the turn runs the ten tool calls",
        idle && steps.len() >= 10,
        format!(
            "{:?}",
            steps.iter().map(|(title, status, output)| (title, status, output.chars().take(120).collect::<String>())).collect::<Vec<_>>()
        ),
    );
    let step = |i: usize| steps.get(i).cloned().unwrap_or((String::new(), ActivityStatus::Running, String::new()));
    // (The work log keeps a tool's first 4,000 characters: the reference's opening table of what each part mimics.)
    let (_, format_status, format_text) = step(0);
    r.d.ok(
        "visual_format with no topic gives the reference's core: a visual's shape, a figure program, the palette (its first 4,000 characters are kept)",
        format_status == ActivityStatus::Completed && format_text.starts_with("### A visual") && format_text.contains("### A figure program") && format_text.contains("figure({ width: 640") && format_text.contains("html_preview") && !format_text.contains("```html example"),
        format_text.chars().take(200).collect::<String>(),
    );
    let (charts_title, charts_status, charts) = step(4);
    r.d.ok(
        "visual_format with a topic gives that topic whole, its first line naming what it mimics",
        charts_status == ActivityStatus::Completed
            && charts_title == "Read the visual format: charts"
            && charts.starts_with("## Charts\n\n`f.plot(data, layout)` takes **Plotly.js**'s traces and layout")
            && charts.contains("**Chart.js**"),
        format!("{charts_title}: {}", charts.chars().take(200).collect::<String>()),
    );
    let (_, two_status, two) = step(5);
    r.d.ok(
        "visual_format with two topics gives both, in the order asked",
        two_status == ActivityStatus::Completed
            && two.starts_with("## Pointer handlers")
            && two.contains("\n## Layout\n")
            && two.find("## Layout") > two.find("**DOM**"),
        two.chars().take(160).collect::<String>(),
    );
    let (_, unknown_status, unknown) = step(6);
    r.d.ok(
        "visual_format with a name that isn't a topic answers with the list of topics",
        unknown_status == ActivityStatus::Completed
            && unknown.starts_with(
                "No topic \"fonts\". The topics are page, shapes, colour, interaction, motion, layout, charts, kits, 3d, examples",
            )
            && unknown.contains("| `kits` |"),
        unknown.chars().take(240).collect::<String>(),
    );
    let (_, faulty_status, faulty) = step(7);
    r.d.ok(
        "html_preview of a visual made wrong gives the layout advice, naming the text and the fix, and says it doesn't stop html_render",
        faulty_status == ActivityStatus::Completed
            && faulty.contains("- layout: the text “a label that runs off the e…” at (560, 64) runs")
            && faulty.contains("past the drawing's right edge")
            && faulty.contains("anchor it 'end'")
            && faulty.contains("1 piece of layout advice above")
            && faulty.contains("No format problems."),
        &faulty,
    );
    let (_, film_status, film) = step(8);
    r.d.ok(
        "html_preview with `frames` gives a film strip a figure that moves or has depth, and says what the learner can do with each",
        film_status == ActivityStatus::Completed
            && film.contains("No problems found. The picture is the test")
            && film.contains("Film strips, one picture each after the first")
            && film.contains("its 3D scene as shown, turned 72° to the right")
            && film.contains("steps 1 to 2 of 2")
            && film.contains("“▶ Play” at 0%, 50%, 100% of its 2.00 s")
            && film.contains("the learner can: turn the 3D scene by dragging it")
            && film.contains("the learner can: step through its 2 steps with Back and Next")
            && film.contains("point at 1 area to see more (hover)"),
        &film,
    );
    let (_, preview_status, preview) = step(1);
    r.d.ok(
        "html_preview draws it as the chat will: its height, both figure programs and no problems",
        preview_status == ActivityStatus::Completed
            && preview.contains("Drawn as the chat will show it")
            && preview.contains("No problems")
            && preview.contains("slider"),
        &preview,
    );
    r.d.ok(
        "an inline svg's gradient, clip path and path marker are drawn, not listed as left out",
        preview_status == ActivityStatus::Completed && !preview.contains("isn't drawn"),
        &preview,
    );
    let (_, refused_status, refused) = step(2);
    r.d.ok(
        "html_render refuses a page outside the format, saying what to fix",
        refused_status == ActivityStatus::Failed && refused.contains("<style>") && refused.contains("visual_format"),
        &refused,
    );
    let (title, shown_status, shown) = step(3);
    let visual = chat_model::visuals::visual_id(&shown).map(str::to_owned);
    let file: Option<PathBuf> = visual.as_ref().and_then(|v| {
        cx.update(|cx| crate::chat::chat_images_dir(&r.vault, chat, cx)).map(|d| d.join("visuals").join(format!("{v}.html")))
    });
    let kept = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    r.d.ok(
        "html_render keeps the page with the chat's images and answers with its marker",
        shown_status == ActivityStatus::Completed
            && title == "Showed Loss"
            && kept.starts_with("<!doctype html>")
            && kept.contains("<title>Loss</title>")
            && kept.contains("f.plot("),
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
    r.d.ok(
        "the visual is its own row, in view once the turn folds, above the reply",
        folded && at.is_some() && reply.is_some_and(|r| at < Some(r)),
        format!("{kinds:?}"),
    );
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    let drawn =
        r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).visual_for_test(&visual).is_some_and(|v| v.read(cx).inline_height() > 200.)))
            .await
            .is_some();
    let view = cx.update(|cx| pane.read(cx).visual_for_test(&visual));
    let report = view.as_ref().and_then(|v| cx.update(|cx| crate::learn::explainer::agent::visual_report(v.read(cx))));
    let height = view.as_ref().map_or(0., |v| cx.update(|cx| v.read(cx).inline_height()));
    r.d.ok(
        "Learn's view draws it in the row: the chart, slider, SVG and graph programs, no problems",
        drawn
            && report.as_ref().is_some_and(|(figures, problems)| {
                figures.len() == 4 && problems.is_empty() && !figures.iter().any(|f| f.contains("error"))
            }),
        format!("{height} pt {report:?}"),
    );
    let sprites = view.as_ref().map(|v| cx.update(|cx| v.read(cx).explainer_sprites_for_test()));
    r.d.ok(
        "the svg's clipped gradient is painted from a sprite",
        sprites.is_some_and(|(made, ready, _)| made >= 1 && ready >= 1),
        format!("{sprites:?}"),
    );
    r.d.shot("visual", r.bounds(pane, cx), cx).await;
    // The second visual, of the wider library: its own row, drawn at its own height, nothing stopped.
    let (rich_title, rich_status, rich_shown) = step(9);
    let rich = chat_model::visuals::visual_id(&rich_shown).map(str::to_owned);
    let rich_at = rich.as_ref().and_then(|id| kinds.iter().position(|k| *k == format!("visual:{id}")));
    let rich_drawn = match &rich {
        Some(id) => {
            r.d.until(10_000, cx, |cx| cx.update(|cx| pane.read(cx).visual_for_test(id).is_some_and(|v| v.read(cx).inline_height() > 900.)))
                .await
                .is_some()
        }
        None => false,
    };
    r.d.frames(600, cx).await;
    let rich_view = rich.as_ref().and_then(|id| cx.update(|cx| pane.read(cx).visual_for_test(id)));
    let rich_report = rich_view.as_ref().and_then(|v| cx.update(|cx| crate::learn::explainer::agent::visual_report(v.read(cx))));
    let rich_height = rich_view.as_ref().map_or(0., |v| cx.update(|cx| v.read(cx).inline_height()));
    // (The scene's picture is made when its drawing is in view; the row is taller than the pane, so its frame is what is asked for.)
    let scene = rich_view.as_ref().is_some_and(|v| {
        cx.update(|cx| {
            v.read(cx)
                .explainer_frames_for_test()
                .first()
                .cloned()
                .flatten()
                .is_some_and(|f| f.shapes.iter().any(|s| s["k"] == json!("scene3d") && s["drag"].is_string()))
        })
    });
    r.d.ok(
        "a visual with a 3D scene, a violin plot, a kit and a timeline is shown: its own row after the first, drawn at its own height, every figure mounted, no problems, the scene in its frame",
        rich_status == ActivityStatus::Completed
            && rich_title == "Showed Kinds"
            && rich_at.is_some_and(|i| Some(i) > at)
            && rich_drawn
            && rich_report.as_ref().is_some_and(|(figures, problems)| figures.len() == 4 && problems.is_empty() && !figures.iter().any(|f| f.contains("error") || f.contains("failed")))
            && scene,
        format!("{rich_title} {rich_status:?} row {rich_at:?} after {at:?}; {rich_height} pt; {rich_report:?}; scene {scene}"),
    );
    if let Some(view) = &rich_view {
        // Its stepper acts in the row, as a learner's click would.
        let stepper = rich_report
            .as_ref()
            .and_then(|(figures, _)| figures.iter().find(|f| f.contains("stepper `")))
            .and_then(|f| f.split("stepper `").nth(1))
            .and_then(|rest| rest.split('`').next())
            .map(str::to_owned);
        if let Some(stepper) = stepper {
            view.update(cx, |p, cx| p.explainer_event(2, json!({ "k": "click", "control": format!("{stepper}:next") }), cx));
            r.d.frames(500, cx).await;
            let after = cx.update(|cx| crate::learn::explainer::agent::visual_report(view.read(cx)));
            r.d.ok(
                "its stepper steps the kit in the row",
                after.as_ref().is_some_and(|(figures, problems)| problems.is_empty() && figures.iter().any(|f| f.contains("2 of 2"))),
                format!("{after:?}"),
            );
        }
    }
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.frames(300, cx).await;
    r.d.shot("visual-kinds", r.bounds(pane, cx), cx).await;
    // The slider acts, as a learner's drag would.
    let slider = report
        .as_ref()
        .and_then(|(figures, _)| figures.iter().find(|f| f.contains("slider `")))
        .and_then(|f| f.split("slider `").nth(1))
        .and_then(|rest| rest.split('`').next())
        .map(str::to_owned);
    if let (Some(view), Some(slider)) = (&view, slider) {
        view.update(cx, |p, cx| p.explainer_event(1, json!({ "k": "input", "control": slider, "value": 0.8 }), cx));
        r.d.frames(300, cx).await;
        let after = cx.update(|cx| crate::learn::explainer::agent::visual_report(view.read(cx)));
        r.d.ok(
            "its slider moves the figure and its readout",
            after.as_ref().is_some_and(|(figures, _)| figures.iter().any(|f| f.contains("rate = 0.8"))),
            format!("{after:?}"),
        );
        r.d.shot("visual-acted", r.bounds(pane, cx), cx).await;
    }
}
