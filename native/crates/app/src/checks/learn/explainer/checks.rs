//! The explainer view's checks for phases 2 and 3 (run from the Learn
//! check, `learn::check`): every interactive figure driven (steppers to the
//! end and back, every choice, buttons, sliders, drags, timers), logged for
//! comparing with the browser (`scripts/learn/explainer_interactions.mjs`
//! replays the log in headless Chrome); real clicks and drags through the
//! window; and a sampler page with the format's other controls and
//! components (play, toggle, text field, timers, checklists and `f.checked`,
//! the stopwatch, Copy buttons, copy and download links, term links) and
//! text selection.

use std::path::Path;

use gpui_kit::*;
use serde_json::{Value, json};

use crate::learn::explainer::engine::{Control, Frame};
use crate::checks::code::check::Driver;
use crate::learn::LearnPane;

fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn with<R>(d: &Driver, view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

fn mouse(d: &Driver, event: PlatformInput, cx: &mut AsyncApp) {
    d.with_window(cx, |window, cx| {
        window.dispatch_event(event, cx);
    });
    d.draw();
}

/// A press and release at `at` (in process, no window-server events).
pub async fn click_at(d: &Driver, at: Point<Pixels>, clicks: usize, shift: bool, cx: &mut AsyncApp) {
    let modifiers = Modifiers { shift, ..Modifiers::default() };
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
    mouse(d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: clicks, first_mouse: false }), cx);
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: clicks }), cx);
    d.frames(60, cx).await;
}

/// Presses at `from`, drags through `steps` to `to`, and lets go.
pub async fn drag(d: &Driver, from: Point<Pixels>, to: Point<Pixels>, steps: usize, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
    mouse(d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }), cx);
    d.frames(20, cx).await;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let position = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
        d.frames(16, cx).await;
    }
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }), cx);
    d.frames(60, cx).await;
}

/// A control as a line of text (the browser replay writes the same).
pub fn summary(control: &Control) -> String {
    match control {
        Control::Button { label, disabled, on, .. } => format!("button {label} disabled={disabled} on={on}"),
        Control::Slider { value, .. } => format!("slider {}", num(*value)),
        Control::Choice { value, .. } => format!("choice {value}"),
        Control::Toggle { value, .. } => format!("toggle {value}"),
        Control::Input { value, .. } => format!("input {value}"),
        Control::Stepper { value, count, word, .. } => format!("stepper {word} {} of {}", *value as i64 + 1, *count as i64),
        Control::Play { label, playing, .. } => format!("play {label} playing={playing}"),
        Control::Unknown => "unknown".into(),
    }
}

fn num(v: f64) -> String {
    let r = (v * 1e6).round() / 1e6;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

/// What a frame shows, for the log: its readout, controls and error.
fn snapshot(frame: Option<&Frame>) -> Value {
    match frame {
        Some(f) => json!({ "readout": f.readout, "controls": f.controls.iter().map(summary).collect::<Vec<_>>(), "error": f.error.as_ref().map(|e| e.lines().next().unwrap_or("").to_owned()), "shapes": f.shapes.len() }),
        None => Value::Null,
    }
}

fn frame_at(view: &Entity<LearnPane>, place: usize, cx: &mut AsyncApp) -> Option<Frame> {
    look(view, cx, |p, _| p.explainer_frames_for_test().get(place).cloned().flatten())
}

/// Every interactive figure of the open explainer driven, each action and
/// what the figure showed after it appended to `log`. Gives (figures
/// driven, actions, figures that stopped).
pub async fn drive_figures(d: &mut Driver, view: &Entity<LearnPane>, file: &str, log: &mut Vec<Value>, cx: &mut AsyncApp) -> (usize, usize, Vec<String>) {
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let (mut driven, mut actions, mut stopped) = (0, 0, Vec::new());
    for (place, frame) in frames.iter().enumerate() {
        let Some(frame) = frame else { continue };
        let interactive = !frame.controls.is_empty() || frame.shapes.iter().any(|s| s.to_string().contains("\"drag\""));
        if !interactive || frame.error.is_some() {
            continue;
        }
        driven += 1;
        log.push(json!({ "file": file, "fig": place, "action": { "k": "mount" }, "frame": snapshot(Some(frame)) }));
        let mut plan: Vec<Value> = Vec::new();
        for control in &frame.controls {
            match control {
                Control::Stepper { id, count, .. } => {
                    for _ in 1..(*count as usize) {
                        plan.push(json!({ "k": "click", "control": format!("{id}:next") }));
                    }
                    plan.push(json!({ "k": "click", "control": format!("{id}:back") }));
                }
                Control::Choice { id, options, .. } => {
                    for (n, (v, _)) in options.iter().enumerate().skip(1).chain(options.iter().enumerate().take(1)) {
                        plan.push(json!({ "k": "choose", "control": id, "value": v, "option": n }));
                    }
                }
                Control::Button { id, disabled: false, .. } => plan.push(json!({ "k": "click", "control": id })),
                Control::Slider { id, min, max, .. } => {
                    let (lo, hi) = (min.as_f64().unwrap_or(0.), max.as_f64().unwrap_or(1.));
                    for v in [lo, hi, lo + (hi - lo) * 0.37] {
                        plan.push(json!({ "k": "input", "control": id, "value": v }));
                    }
                }
                Control::Toggle { id, value, .. } => {
                    plan.push(json!({ "k": "input", "control": id, "value": !value }));
                    plan.push(json!({ "k": "input", "control": id, "value": value }));
                }
                Control::Input { id, .. } => plan.push(json!({ "k": "input", "control": id, "value": "abc" })),
                Control::Play { id, .. } => {
                    plan.push(json!({ "k": "click", "control": id }));
                    plan.push(json!({ "k": "wait" }));
                }
                _ => {}
            }
        }
        // Drags: each handle moved left, then right of where it was.
        // (Found when the drag runs: a control may have moved the handle.)
        for n in 0..crate::learn::explainer::paint::handle_centres(&frame.shapes).len().min(3) {
            plan.push(json!({ "k": "drag", "handle": n, "by": [-40., 10.] }));
            plan.push(json!({ "k": "drag", "handle": n, "by": [70., -15.] }));
        }
        for action in plan {
            let mut action = action;
            match action["k"].as_str().unwrap_or("") {
                "drag" => {
                    let shapes = frame_at(view, place, cx).map(|f| f.shapes).unwrap_or_default();
                    let centre = crate::learn::explainer::paint::handle_centres(&shapes).get(action["handle"].as_u64().unwrap_or(0) as usize).map(|(_, x, y)| (*x, *y));
                    let f = centre.unwrap_or((-1000., -1000.));
                    let t = (f.0 + action["by"][0].as_f64().unwrap_or(0.) as f32, f.1 + action["by"][1].as_f64().unwrap_or(0.) as f32);
                    action["from"] = json!([f.0, f.1]);
                    action["to"] = json!([t.0, t.1]);
                    if let Some(handle) = crate::learn::explainer::paint::handle_at(&shapes, f.0, f.1, 3.) {
                        with(d, view, cx, |p, _, cx| p.explainer_grab(place, handle, cx));
                        for s in 1..=4 {
                            let k = s as f32 / 4.;
                            with(d, view, cx, |p, _, cx| p.explainer_drag(f.0 + (t.0 - f.0) * k, f.1 + (t.1 - f.1) * k, cx));
                        }
                        with(d, view, cx, |p, _, cx| p.explainer_release(cx));
                    } else {
                        action["missed"] = json!(true);
                    }
                }
                "wait" => {}
                _ => {
                    let event = action.clone();
                    with(d, view, cx, |p, _, cx| p.explainer_event(place, event, cx));
                }
            }
            d.frames(30, cx).await;
            // A figure waiting for time: wait until it's done (4 s at most), and log how long.
            let started = std::time::Instant::now();
            let waiting = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer_timing_for_test(place)).is_some_and(|t| t.pending);
            if waiting(cx) {
                d.until(4000, cx, |cx| !waiting(cx)).await;
                d.frames(30, cx).await;
                action["waited"] = json!(started.elapsed().as_millis() as u64);
            }
            actions += 1;
            let shown = frame_at(view, place, cx);
            if let Some(error) = shown.as_ref().and_then(|f| f.error.clone()) {
                stopped.push(format!("{file} figure {place}: {}", error.lines().next().unwrap_or("")));
            }
            log.push(json!({ "file": file, "fig": place, "action": action, "frame": snapshot(shown.as_ref()) }));
        }
    }
    (driven, actions, stopped)
}

/// Each checklist's first item ticked, then unticked: every figure's frame
/// logged after each (figures reading `f.checked` redraw). Gives the ticks made.
pub async fn tick_checklists(d: &mut Driver, view: &Entity<LearnPane>, file: &str, log: &mut Vec<Value>, cx: &mut AsyncApp) -> usize {
    let lists: Vec<String> = look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.ticks.borrow().keys().cloned().collect()).unwrap_or_default());
    let mut lists = lists;
    lists.sort();
    let mut made = 0;
    for list in lists {
        for _ in 0..2 {
            with(d, view, cx, |p, _, cx| p.toggle_explainer_tick(&list, 0, cx));
            d.frames(40, cx).await;
            made += 1;
            let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
            let shown: serde_json::Map<String, Value> = frames.iter().enumerate().filter_map(|(i, f)| f.as_ref().map(|f| (i.to_string(), snapshot(Some(f))))).collect();
            let ticks = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.ticks.borrow().get(&list).cloned()));
            log.push(json!({ "file": file, "fig": null, "action": { "k": "tick", "list": list, "item": 0, "ticks": ticks }, "frames": shown }));
        }
    }
    made
}

/// Scrolls the explainer so a window y is in view; gives how far it moved.
async fn reveal(d: &Driver, view: &Entity<LearnPane>, y: Pixels, cx: &mut AsyncApp) -> f32 {
    reveal_at(d, view, y, 300., cx).await
}

/// Scrolls the explainer so a window y is `below` the top of its frame.
async fn reveal_at(d: &Driver, view: &Entity<LearnPane>, y: Pixels, below: f32, cx: &mut AsyncApp) -> f32 {
    let (scrolled, max, top) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let target = (scrolled + f32::from(y) - top - below).clamp(0., max);
    with(d, view, cx, |p, _, cx| p.scroll_explainer_for_test(target, cx));
    d.frames(120, cx).await;
    target - scrolled
}

/// A control button's bounds, scrolled into view first.
async fn control_bounds(d: &Driver, view: &Entity<LearnPane>, key: &str, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    let find = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().get(key).copied()));
    let b = find(cx)?;
    reveal(d, view, b.origin.y, cx).await;
    find(cx)
}

/// Real clicks on a stepper's Next and Back, through the window.
pub async fn click_stepper(d: &mut Driver, view: &Entity<LearnPane>, file: &str, cx: &mut AsyncApp) {
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let Some((place, id, before)) = frames.iter().enumerate().find_map(|(i, f)| {
        f.as_ref()?.controls.iter().find_map(|c| match c {
            Control::Stepper { id, value, .. } => Some((i, id.clone(), *value)),
            _ => None,
        })
    }) else {
        return;
    };
    let value = |cx: &mut AsyncApp| frame_at(view, place, cx).and_then(|f| f.controls.iter().find_map(|c| if let Control::Stepper { id: i, value, .. } = c { (*i == id).then_some(*value) } else { None }));
    let next = control_bounds(d, view, &format!("explainer-f{place}-{id}-next"), cx).await;
    if let Some(b) = next {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let after = value(cx);
    d.shot("explainer-stepper-clicked", None, cx).await;
    let back = control_bounds(d, view, &format!("explainer-f{place}-{id}-back"), cx).await;
    if let Some(b) = back {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let back_to = value(cx);
    d.ok(&format!("{file}: clicking a stepper's Next and Back (real clicks) steps it on and back"), next.is_some() && after == Some(before + 1.) && back_to == Some(before), format!("{before} → {after:?} → {back_to:?}, buttons at {next:?} {back:?}"));
}

/// A real drag of a figure's handle through the window.
pub async fn drag_handle(d: &mut Driver, view: &Entity<LearnPane>, file: &str, cx: &mut AsyncApp) {
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let Some((place, (_, x, y))) = frames.iter().enumerate().find_map(|(i, f)| crate::learn::explainer::paint::handle_centres(&f.as_ref()?.shapes).into_iter().next().map(|h| (i, h))) else { return };
    let drawn = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.drawings.borrow().get(&place).copied()));
    let Some((origin, scale)) = drawn(cx) else {
        d.ok(&format!("{file}: a figure with a handle is drawn"), false, "no drawing recorded");
        return;
    };
    let moved = reveal(d, view, origin.y + px(y * scale), cx).await;
    let (origin, scale) = drawn(cx).unwrap_or((point(origin.x, origin.y - px(moved)), scale));
    let before = frame_at(view, place, cx);
    let from = point(origin.x + px(x * scale), origin.y + px(y * scale));
    let to = point(from.x - px(60. * scale), from.y);
    let frames_before = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    // Timed: each move of the drag is handled and the window drawn at once
    // (the figure's script, the page's render, layout, prepaint and paint).
    with(d, view, cx, |p, _, _| {
        if let Some(e) = p.explainer.as_ref() {
            e.live.render_ms.set((0., 0.));
        }
    });
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
    mouse(d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }), cx);
    d.frames(20, cx).await;
    let mut moves = Vec::new();
    let steps = 24;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let position = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        let at = std::time::Instant::now();
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
        moves.push(at.elapsed().as_secs_f32() * 1000.);
        d.frames(4, cx).await;
    }
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }), cx);
    d.frames(60, cx).await;
    moves.sort_by(f32::total_cmp);
    let (median, worst) = (moves[moves.len() / 2], moves[moves.len() - 1]);
    let after = frame_at(view, place, cx);
    let frames_after = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let released = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.live.drag.borrow().is_none()));
    let changed = before.as_ref().map(|f| (&f.readout, f.shapes.len())) != after.as_ref().map(|f| (&f.readout, f.shapes.len())) || before.as_ref().map(|f| serde_json::to_string(&f.shapes).unwrap_or_default()) != after.as_ref().map(|f| serde_json::to_string(&f.shapes).unwrap_or_default());
    let (last, longest) = look(view, cx, |p, _| p.explainer.as_ref().map_or((0., 0.), |e| e.live.render_ms.get()));
    log::info!("learn: {file}: a drag's move, handled and drawn: median {median:.1} ms, worst {worst:.1} ms of {steps}; the page's render {last:.1} ms (longest {longest:.1} ms)");
    d.shot("explainer-dragged", None, cx).await;
    d.ok(&format!("{file}: dragging a handle (a real drag) redraws its figure from the drag, then lets go"), changed && frames_after > frames_before + 2 && released, format!("{} frames, changed {changed}, released {released}, readout {:?}", frames_after - frames_before, after.as_ref().and_then(|f| f.readout.clone())));
}

const SAMPLER_TERMS: &str = "---\ndate: \"2026-10-30\"\n---\n# Terminology\n\n- **Upstream gradient**: the gradient of an operation's output, `out.grad`. Known before you reach the operation.\n- **Leaf**: a node no operation produced.\n";

/// A page with the format's other controls and components.
fn sampler_page() -> String {
    r##"<!doctype html>
<meta charset="utf-8">
<title>Sampler</title>
<script src="explainer.js"></script>
<header><p class="kicker">Check</p><h1>Sampler</h1><p class="byline">Every control and component.</p></header>
<section id="one"><h2>Controls</h2>
<p>The <term-link term="upstream gradient">upstream gradient</term-link> flows back, and a <term-link term="tensor">tensor</term-link> isn't defined. Then $x^2$ is a formula.</p>
<figure id="fig-play"><script>
figure({ width: 300, height: 80 }, f => {
  const p = f.play('▶ Play', { duration: 0.6 });
  const t = f.toggle('Show grid', false);
  const name = f.input('Name', { placeholder: 'type here' });
  let ticks = 0;
  f.every(150, () => { ticks++; if (ticks >= 3) f.clearTimers(); });
  return () => {
    f.rect(10, 10, 20 + 260 * Math.min(1, p.value / 0.6), 30, { fill: 'blue-soft' });
    f.readout(`played ${p.value >= 0.6 ? 'all' : 'part'}, grid ${t.value ? 'on' : 'off'}, name ${name.value || '-'}, ticks ${ticks}`);
  };
});
</script><figcaption>Play, a toggle, a text field and a timer.</figcaption></figure>
<ul class="checklist" id="spec-a"><li data-minutes="5">First task.</li><li>Second task.</li></ul>
<figure id="fig-ticks"><script>
figure({ width: 200, height: 40 }, f => () => {
  const t = f.checked('spec-a') || [];
  f.readout(`ticked ${t.filter(Boolean).length} of ${t.length}`);
});
</script></figure>
<stop-watch laps="Part A"></stop-watch>
<pre id="src"><code class="language-python">def f(x):
    return x * 2</code></pre>
<p><a data-copy href="#src">Copy f.py</a> or <a download="f.py" href="#src"></a>.</p>
<table><thead><tr><th>Name</th><th>Value</th></tr></thead><tbody><tr><td>a</td><td>1</td></tr></tbody></table>
</section>
"##
    .to_owned()
}

/// The sampler page: its controls, components and selection.
pub async fn sampler(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    crate::app_clipboard::use_test_clipboard();
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Sampler.html"), sampler_page());
    let _ = std::fs::write(content.join(crate::learn::explainer::terms::FILE), SAMPLER_TERMS);
    let path = format!("{folder}/Sampler.html");
    let downloads = crate::checks::learn::check::scratch_dir().join("Downloads");
    crate::learn::explainer::components::set_test_downloads(Some(downloads.clone()));
    // Kept state from an earlier run is forgotten first.
    crate::learn::explainer::store::save(vault, &path, "checklist:spec-a", Value::Null);
    crate::learn::explainer::store::save(vault, &path, "stop-watch:0", Value::Null);

    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d.until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0))).await.is_some();
    d.frames(300, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok("the sampler page draws in the format (no problems), its figures mounted", loaded && report.as_ref().is_some_and(|r| r.mounted == r.programs && r.failed.is_empty() && r.problems.is_empty()), format!("{report:?}"));
    // `f.every` from setup ticks three times by itself, then stops.
    let readout = |cx: &mut AsyncApp, place: usize| frame_at(view, place, cx).and_then(|f| f.readout).unwrap_or_default();
    let ticked = d.until(3000, cx, |cx| readout(cx, 0).contains("ticks 3")).await.is_some();
    let idle = look(view, cx, |p, _| p.explainer_timing_for_test(0)).is_some_and(|t| !t.pending);
    d.ok("a timer started in setup (f.every) ticks the figure until it clears itself", ticked && idle, readout(cx, 0));
    // Play: animated every display frame, then Replay.
    let play = frame_at(view, 0, cx).and_then(|f| f.controls.iter().find_map(|c| if let Control::Play { id, .. } = c { Some(id.clone()) } else { None })).unwrap_or_default();
    let frames_before = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let pressed = control_bounds(d, view, &format!("explainer-f0-{play}-p"), cx).await;
    if let Some(b) = pressed {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let animating = look(view, cx, |p, _| p.explainer_timing_for_test(0)).is_some_and(|t| t.animating);
    let done = d.until(3000, cx, |cx| readout(cx, 0).contains("played all")).await.is_some();
    d.frames(100, cx).await;
    let frames_after = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let label = frame_at(view, 0, cx).and_then(|f| f.controls.iter().find_map(|c| if let Control::Play { label, .. } = c { Some(label.clone()) } else { None })).unwrap_or_default();
    let (last, longest) = look(view, cx, |p, _| p.explainer.as_ref().map_or((0., 0.), |e| e.live.render_ms.get()));
    log::info!("learn: the sampler page builds in {last:.1} ms (longest {longest:.1} ms); Play gave {} frames", frames_after - frames_before);
    d.ok("Play (a real click) animates its figure every frame to the end, then offers Replay", pressed.is_some() && animating && done && frames_after > frames_before + 5 && label.contains("Replay"), format!("animating {animating}, {} frames, label {label:?}, readout {:?}", frames_after - frames_before, readout(cx, 0)));
    // The readout faded in when it changed.
    let fading = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.live.readout_at.borrow().contains_key(&0)));
    d.ok("a changed readout fades in (its fade started)", fading, "");
    // A toggle and a text field.
    let toggle = frame_at(view, 0, cx).and_then(|f| f.controls.iter().find_map(|c| if let Control::Toggle { id, .. } = c { Some(id.clone()) } else { None })).unwrap_or_default();
    with(d, view, cx, |p, _, cx| p.explainer_event(0, json!({ "k": "input", "control": toggle, "value": true }), cx));
    d.frames(60, cx).await;
    let field_id = frame_at(view, 0, cx).and_then(|f| f.controls.iter().find_map(|c| if let Control::Input { id, .. } = c { Some(id.clone()) } else { None })).unwrap_or_default();
    let field = control_bounds(d, view, &format!("explainer-f0-{field_id}-i"), cx).await;
    if let Some(b) = field {
        click_at(d, b.center(), 1, false, cx).await;
        d.type_text("Ada");
        d.frames(100, cx).await;
    }
    d.ok("a toggle and a text field (clicked and typed into for real) redraw the figure", field.is_some() && readout(cx, 0).contains("grid on") && readout(cx, 0).contains("name Ada"), format!("{} (field at {field:?})", readout(cx, 0)));
    d.shot("explainer-sampler", None, cx).await;

    // Checklists: ticking one redraws the figure that reads it, and is kept.
    d.ok("a figure reads the checklist's ticks (f.checked)", readout(cx, 1) == "ticked 0 of 2", readout(cx, 1));
    let tick = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().get("tick").copied()));
    let _ = tick;
    with(d, view, cx, |p, _, cx| p.toggle_explainer_tick("spec-a", 1, cx));
    d.frames(60, cx).await;
    let kept = crate::learn::explainer::store::load(vault, &path);
    d.ok("ticking a checklist item redraws the figure reading it and keeps the tick (support folder)", readout(cx, 1) == "ticked 1 of 2" && kept.get("checklist:spec-a") == Some(&json!([1])), format!("{:?} {kept:?}", readout(cx, 1)));
    // Stopwatch: Start, a lap, Stop; kept.
    with(d, view, cx, |p, _, cx| p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Start, cx));
    d.frames(1200, cx).await;
    with(d, view, cx, |p, _, cx| p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Lap("Part A".into()), cx));
    with(d, view, cx, |p, _, cx| p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Stop, cx));
    d.frames(60, cx).await;
    let watch = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.stopwatches.borrow().get("stop-watch:0").cloned())).unwrap_or_default();
    let kept = crate::learn::explainer::store::load(vault, &path).get("stop-watch:0").cloned();
    d.ok("the stopwatch runs, takes a lap and stops, kept across runs", watch.end.is_some_and(|e| e >= 1000.) && watch.laps.contains_key("Part A") && kept.is_some(), format!("{watch:?} {kept:?}"));

    // Reopened: the tick and the stopwatch are as they were left.
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(60, cx).await;
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    d.until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0))).await;
    d.frames(200, cx).await;
    let ticks = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.ticks.borrow().get("spec-a").cloned()));
    let watch_again = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.stopwatches.borrow().get("stop-watch:0").cloned()));
    d.ok("reopened, the explainer keeps its ticks (and the figure reads them) and its stopwatch", ticks == Some(vec![false, true]) && readout(cx, 1) == "ticked 1 of 2" && watch_again.as_ref() == Some(&watch), format!("{ticks:?} {:?} {watch_again:?}", readout(cx, 1)));

    // Copy and download.
    with(d, view, cx, |p, _, cx| p.explainer_link(&crate::learn::explainer::page::LinkAction::Copy { target: "src".into() }, cx));
    d.frames(30, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|i| i.text());
    let wanted = "def f(x):\n    return x * 2";
    let link_says = look(view, cx, |p, _| p.explainer_copied("link:src"));
    d.ok("a copy link copies its listing's text, and reads Copied", copied.as_deref() == Some(wanted) && link_says, format!("{copied:?} {link_says}"));
    with(d, view, cx, |p, _, cx| p.explainer_link(&crate::learn::explainer::page::LinkAction::Download { file: "f.py".into(), target: "src".into() }, cx));
    d.frames(30, cx).await;
    let saved = std::fs::read_to_string(downloads.join("f.py")).ok();
    d.ok("a download link saves its listing's text as the file", saved.as_deref() == Some(wanted), format!("{saved:?}"));
    // The listing's Copy button, on hover.
    let units = look(view, cx, |p, _| p.explainer_units_for_test());
    let code = units.iter().find(|u| u.2.kind == "code").cloned();
    if let Some((_, _, _, b)) = &code {
        reveal(d, view, b.origin.y, cx).await;
    }
    let units = look(view, cx, |p, _| p.explainer_units_for_test());
    let code = units.iter().find(|u| u.2.kind == "code").cloned();
    let copy_button = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().iter().find(|(k, _)| k.starts_with("explainer-copy-")).map(|(_, b)| *b)));
    if let Some((_, _, _, b)) = &code {
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: b.center(), pressed_button: None, modifiers: Modifiers::default() }), cx);
        d.frames(60, cx).await;
    }
    d.shot("explainer-copy-hover", None, cx).await;
    let copy_button = copy_button.or_else(|| look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().iter().find(|(k, _)| k.starts_with("explainer-copy-")).map(|(_, b)| *b))));
    if let Some(b) = copy_button {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let copied = crate::app_clipboard::test_copied().last().and_then(|i| i.text());
    d.ok("a listing's Copy button (a real click) copies its text", copy_button.is_some() && copied.as_deref() == Some(wanted), format!("{copied:?} at {copy_button:?}"));

    // Term links: hovering shows the definition, or that it isn't defined.
    let units = look(view, cx, |p, _| p.explainer_units_for_test());
    let prose = units.iter().find(|u| u.1.starts_with("The upstream gradient")).cloned();
    let mut cards = (None, None);
    if let Some((index, text, _, b)) = &prose {
        reveal(d, view, b.origin.y, cx).await;
        for (word, slot) in [("upstream", 0), ("tensor", 1)] {
            let at = text.find(word).unwrap_or(0) + 2;
            if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, at)) {
                mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }), cx);
                d.frames(80, cx).await;
                let hovered = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().as_ref().map(|h| h.0.clone())));
                let found = hovered.as_ref().and_then(|t| look(view, cx, |p, _| p.explainer_terms().and_then(|terms| terms.find(t).map(|e| e.1.clone()))));
                if slot == 0 {
                    d.shot("explainer-term", None, cx).await;
                    cards.0 = Some((hovered, found));
                } else {
                    cards.1 = Some((hovered, found));
                }
            }
        }
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: point(px(5.), px(5.)), pressed_button: None, modifiers: Modifiers::default() }), cx);
        d.frames(60, cx).await;
    }
    let gone = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.term_hover.borrow().is_none()));
    d.ok(
        "hovering a term link shows its definition from Terminology.md; one not there says so; moving off hides it",
        matches!(&cards.0, Some((Some(t), Some(def))) if t == "upstream gradient" && def.contains("out.grad")) && matches!(&cards.1, Some((Some(t), None)) if t == "tensor") && gone,
        format!("{cards:?}, gone {gone}"),
    );
    // The page scrolled under a resting pointer: the card leaves with its link (or moves to the one now under the pointer).
    if let Some((index, text, _, _)) = &prose {
        let at = text.find("upstream").unwrap_or(0) + 2;
        if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, at)) {
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }), cx);
            d.frames(80, cx).await;
            let before = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().clone()));
            mouse(d, PlatformInput::ScrollWheel(ScrollWheelEvent { position: p, delta: ScrollDelta::Pixels(point(px(0.), px(-60.))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved }), cx);
            d.frames(80, cx).await;
            let after = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().clone()));
            let follows = after.as_ref().is_none_or(|(_, b)| b.contains(&p));
            d.ok("scrolling the page under a still pointer takes a term's card with its link: it goes, or shows for the link now under the pointer", before.is_some() && follows, format!("{before:?} → {after:?} at {p:?}"));
        }
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: point(px(5.), px(5.)), pressed_button: None, modifiers: Modifiers::default() }), cx);
        d.frames(30, cx).await;
    }

    // Selection: a double click selects a word; a drag across blocks selects their text; ⌘C copies it.
    if let Some((index, text, _, _)) = &prose {
        let at = text.find("flows").unwrap_or(0) + 1;
        if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, at)) {
            click_at(d, p, 1, false, cx).await;
            click_at(d, p, 2, false, cx).await;
        }
        let word = look(view, cx, |p, _| p.explainer_selection());
        d.ok("a double click selects a word of the prose", word.as_ref().is_some_and(|s| s.text == "flows" && s.start.section.as_ref().is_some_and(|(n, t)| *n == 1 && t == "Controls")), format!("{word:?}"));
        // From "formula" to the end of the code listing's first line (both in view).
        if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, 0)) {
            reveal_at(d, view, p.y, 20., cx).await;
        }
        let units = look(view, cx, |p, _| p.explainer_units_for_test());
        let first_code = units.iter().find(|u| u.2.kind == "code").cloned();
        let from = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find("formula").unwrap_or(0)));
        let to = first_code.as_ref().and_then(|(i, t, _, _)| look(view, cx, |p, _| p.explainer_point_for_test(*i, t.len())));
        if let (Some(from), Some(to)) = (from, to) {
            drag(d, from, to, 8, cx).await;
        }
        let across = look(view, cx, |p, _| p.explainer_selection());
        d.shot("explainer-selection", None, cx).await;
        d.key(8, "c", crate::checks::code::check::CMD);
        d.frames(60, cx).await;
        let copied = crate::app_clipboard::test_copied().last().and_then(|i| i.text());
        let ok = across.as_ref().is_some_and(|s| s.text.starts_with("formula.") && s.text.contains("Play, a toggle") && s.text.ends_with("def f(x):") && s.start.kind == "paragraph" && s.end.kind == "code");
        d.ok("a drag selects across paragraphs, a caption, a checklist and into a code listing; ⌘C copies it as plain text", ok && copied == across.as_ref().map(|s| s.text.clone()), format!("{across:?} copied {copied:?} from {from:?} to {to:?}"));
        // Math copies as its TeX; shift-click extends.
        let start = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find("Then").unwrap_or(0)));
        let end = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find(" is a").unwrap_or(0)));
        if let (Some(start), Some(end)) = (start, end) {
            click_at(d, start, 1, false, cx).await;
            click_at(d, end, 1, true, cx).await;
        }
        let math = look(view, cx, |p, _| p.explainer_selection());
        d.ok("shift-click extends the selection; a formula copies as its TeX in $…$", math.as_ref().is_some_and(|s| s.text == "Then $x^2$"), format!("{math:?}"));
        // A table's cells copy tab-separated by row.
        let units = look(view, cx, |p, _| p.explainer_units_for_test());
        let cells: Vec<_> = units.iter().filter(|u| u.2.kind == "cell").cloned().collect();
        if let (Some(first), Some(last)) = (cells.first(), cells.last()) {
            let a = look(view, cx, |p, _| p.explainer_point_for_test(first.0, 0));
            let b = look(view, cx, |p, _| p.explainer_point_for_test(last.0, last.1.len()));
            if let (Some(a), Some(b)) = (a, b) {
                reveal(d, view, a.y, cx).await;
                let a = look(view, cx, |p, _| p.explainer_point_for_test(first.0, 0)).unwrap_or(a);
                let b = look(view, cx, |p, _| p.explainer_point_for_test(last.0, last.1.len())).unwrap_or(b);
                drag(d, a, b, 6, cx).await;
            }
        }
        let table = look(view, cx, |p, _| p.explainer_selection());
        d.ok("a table's cells select as rows of tab-separated cells", table.as_ref().is_some_and(|s| s.text == "Name\tValue\na\t1"), format!("{table:?}"));
        // A press away from the text (the page's margin, level with a paragraph) clears it.
        let units = look(view, cx, |p, _| p.explainer_units_for_test());
        let margin = units.iter().find(|u| u.2.kind == "cell").map(|u| point(u.3.left() - px(14.), u.3.center().y));
        if let Some(at) = margin {
            click_at(d, at, 1, false, cx).await;
        }
        let cleared = look(view, cx, |p, _| p.explainer_selection()).is_none();
        d.ok("a press away from the text clears the selection", cleared, "");
        // Readouts and panels are text like the rest.
        let units = look(view, cx, |p, _| p.explainer_units_for_test());
        let readouts = units.iter().filter(|u| u.2.kind == "readout").count();
        d.ok("a figure's readout is selectable (and findable) text", readouts > 0, format!("{readouts} readout units"));
        // Find: ⌘F, a query, every match marked, Enter steps, Escape closes it (not the page).
        let focus = look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.focus.clone()));
        if let Some(focus) = focus {
            with(d, view, cx, move |_, window, cx| focus.focus(window, cx));
        }
        d.key(3, "f", crate::checks::code::check::CMD);
        d.frames(30, cx).await;
        let opened = look(view, cx, |p, _| p.explainer_find_for_test().is_some());
        with(d, view, cx, |p, window, cx| p.set_explainer_find_for_test("the", window, cx));
        d.frames(40, cx).await;
        let found = look(view, cx, |p, _| p.explainer_find_for_test());
        d.shot("explainer-find", None, cx).await;
        d.key(36, "\r", 0);
        d.frames(30, cx).await;
        let stepped = look(view, cx, |p, _| p.explainer_find_for_test()).and_then(|f| f.1);
        let all = found.as_ref().map_or(0, |f| f.0.len());
        let in_text = found.as_ref().is_some_and(|(m, _)| m.iter().all(|(u, a, b)| units.iter().find(|x| x.0 == *u).is_some_and(|x| x.1[*a..*b].eq_ignore_ascii_case("the"))));
        d.ok("⌘F opens Find; every match of the query (any case) is found in the page's text; Enter steps to the next", opened && all > 1 && in_text && found.as_ref().and_then(|f| f.1) == Some(0) && stepped == Some(1), format!("opened {opened}, {all} matches, stepped to {stepped:?}"));
        d.key(53, "\u{1b}", 0);
        d.frames(30, cx).await;
        let closed = look(view, cx, |p, _| p.explainer.is_some() && p.explainer_find_for_test().is_none());
        d.ok("Escape closes Find and keeps the page open", closed, "");
        // A drag past the page's bottom edge scrolls it, and the selection follows.
        with(d, view, cx, |p, _, _| {
            if let Some(e) = p.explainer.as_ref() {
                e.scroll.set_offset(point(px(0.), px(0.)));
            }
        });
        d.frames(30, cx).await;
        let view_bounds = look(view, cx, |p, _| p.explainer.as_ref().map(|e| (e.scroll.bounds(), e.scroll.max_offset().y)));
        let start = look(view, cx, |p, _| p.explainer_point_for_test(*index, 0));
        if let (Some((bounds, max)), Some(from)) = (view_bounds, start) {
            let modifiers = Modifiers::default();
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
            mouse(d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }), cx);
            d.frames(10, cx).await;
            let below = point(from.x, bounds.bottom() + px(30.));
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: below, pressed_button: Some(MouseButton::Left), modifiers }), cx);
            d.frames(90, cx).await;
            let scrolled = look(view, cx, |p, _| p.explainer.as_ref().map_or(px(0.), |e| -e.scroll.offset().y));
            mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: below, modifiers, click_count: 1 }), cx);
            d.frames(30, cx).await;
            let selected = look(view, cx, |p, _| p.explainer_selection());
            let stopped = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.autoscroll.is_none()));
            d.ok("dragging a selection past the page's bottom edge scrolls the page, the selection following; letting go stops it", max > px(0.) && scrolled > px(60.) && selected.as_ref().is_some_and(|s| s.text.len() > text.len()) && stopped, format!("scrolled {scrolled:?} of {max:?}, {} chars selected, stopped {stopped}", selected.as_ref().map_or(0, |s| s.text.len())));
            click_at(d, point(bounds.left() + px(4.), bounds.top() + px(4.)), 1, false, cx).await;
        }
    } else {
        d.ok("the sampler's prose is selectable text", false, format!("{} units", units.len()));
    }
    crate::learn::explainer::components::set_test_downloads(None);
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(60, cx).await;
}

/// The open explainer's figures driven (logged), then a real click on a
/// stepper and a real drag of a handle, when it has them.
pub async fn interactions(d: &mut Driver, view: &Entity<LearnPane>, file: &str, log: &mut Vec<Value>, cx: &mut AsyncApp) {
    let (driven, actions, stopped) = drive_figures(d, view, file, log, cx).await;
    let ticks = tick_checklists(d, view, file, log, cx).await;
    if ticks > 0 {
        let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
        d.ok(&format!("{file}: ticking its checklists ({ticks} ticks) redraws the figures that read them, without an error"), frames.iter().flatten().all(|f| f.error.is_none()), format!("{ticks} ticks"));
    }
    log::info!("learn: {file}: {driven} interactive figures driven, {actions} actions");
    d.ok(&format!("{file}: every interactive figure driven (steppers, choices, buttons, sliders, drags, timers) without an error"), stopped.is_empty(), format!("{driven} figures, {actions} actions, stopped: {stopped:?}"));
    click_stepper(d, view, file, cx).await;
    drag_handle(d, view, file, cx).await;
}

/// The interactions' log (`explainer-interactions.json` beside the pictures),
/// for `scripts/learn/explainer_interactions.mjs` to replay in a browser.
pub fn write_log(d: &Driver, log: &[Value]) {
    let file = d.dir.join("explainer-interactions.json");
    match std::fs::write(&file, serde_json::to_string_pretty(log).unwrap_or_default()) {
        Ok(()) => log::info!("learn: {} interactions logged in {}", log.len(), file.display()),
        Err(error) => log::warn!("learn: couldn't write {}: {error}", file.display()),
    }
}

/// A long page for reading: five sections, subheads in two of them.
fn reading_page() -> String {
    let paragraph = |n: usize| format!("<p>{}</p>", (0..90).map(|i| ["the", "gradient", "flows", "back", "through", "each", "node", "of", "graph"][(i + n) % 9]).collect::<Vec<_>>().join(" "));
    let mut html = String::from("<!doctype html>\n<meta charset=\"utf-8\">\n<title>Reading page</title>\n<script src=\"explainer.js\"></script>\n<header><h1>Reading page</h1><p class=\"byline\">A long page for the reader's checks.</p></header>\n");
    html.push_str(&paragraph(0));
    for s in 1..=5 {
        html.push_str(&format!("<section id=\"s{s}\"><h2>Section {s}</h2>"));
        for k in 0..5 {
            html.push_str(&paragraph(s + k));
        }
        if s == 2 || s == 4 {
            html.push_str(&format!("<h3 id=\"s{s}-sub\">Subhead {s}</h3>"));
            html.push_str(&paragraph(s));
            html.push_str(&paragraph(s + 1));
        }
        if s == 4 {
            html.push_str("<h4>A detail</h4>");
            html.push_str(&paragraph(7));
        }
        html.push_str("</section>\n");
    }
    html
}

/// A wheel scroll over the page, through the window.
async fn wheel(d: &Driver, view: &Entity<LearnPane>, dy: f32, cx: &mut AsyncApp) {
    let Some(bounds) = look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.scroll.bounds())) else { return };
    let at = point(bounds.center().x, bounds.top() + px(200.));
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
    mouse(d, PlatformInput::ScrollWheel(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(-dy))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved }), cx);
    d.frames(80, cx).await;
}

/// Reading an explainer as a book (docs/learn-dashboard.md): the outline
/// (hidden, toggled, its sections in order with their levels, a real click
/// scrolling to one, the current one following the scroll), the foot's
/// percent and minutes changing as the page scrolls (and a click on its
/// track), the reading settings changing the page and kept, and the place
/// kept across reopening.
pub async fn reading(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    use crate::learn::explainer::reading::{LineSpacing, ReadingSettings};
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Reading page.html"), reading_page());
    let path = format!("{folder}/Reading page.html");
    crate::learn::explainer::store::save(vault, &path, crate::learn::explainer::reading::KEY, Value::Null);
    with(d, view, cx, |p, _, cx| p.set_reading_settings_for_test(ReadingSettings::default(), cx));
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d.until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0))).await.is_some();
    d.frames(200, cx).await;
    let (outline_open, settings_open, _) = look(view, cx, |p, _| p.reading_chrome_for_test());
    d.ok("an explainer opens with its outline and settings hidden", loaded && !outline_open && !settings_open, format!("loaded {loaded}, outline {outline_open}, settings {settings_open}"));
    let (entries, at_top) = look(view, cx, |p, _| p.explainer_outline_for_test()).unwrap_or_default();
    let expected: Vec<(u8, Option<usize>, String)> = vec![
        (1, Some(1), "Section 1".into()),
        (1, Some(2), "Section 2".into()),
        (2, None, "Subhead 2".into()),
        (1, Some(3), "Section 3".into()),
        (1, Some(4), "Section 4".into()),
        (2, None, "Subhead 4".into()),
        (3, None, "A detail".into()),
        (1, Some(5), "Section 5".into()),
    ];
    d.ok("the outline lists the sections and subheads in order, with their levels", entries == expected, format!("{entries:?}"));
    let total = at_top.as_ref().map_or(0., |p| p.seconds_left);
    d.ok("at the top the foot reads 0% and the whole page's time", at_top.as_ref().is_some_and(|p| p.fraction == 0. && p.seconds_left > 60.), format!("{at_top:?}"));
    d.shot("explainer-reading", None, cx).await;

    // The outline, toggled from the bar.
    with(d, view, cx, |p, _, cx| p.toggle_explainer_outline(cx));
    d.frames(150, cx).await;
    let shown = look(view, cx, |p, _| p.reading_chrome_for_test().0) && look(view, cx, |p, _| p.outline_row_for_test(0)).is_some();
    d.ok("the outline button shows the outline", shown, "");
    d.shot("explainer-outline", None, cx).await;

    // Scrolled with the wheel: the percent rises, the minutes fall, the current section follows.
    wheel(d, view, 1400., cx).await;
    wheel(d, view, 1400., cx).await;
    let marks = look(view, cx, |p, _| p.explainer_marks_for_test());
    let (_, middle) = look(view, cx, |p, _| p.explainer_outline_for_test()).unwrap_or_default();
    let (scrolled, max, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let view_h = look(view, cx, |p, _| p.explainer.as_ref().map_or(0., |e| f32::from(e.scroll.bounds().size.height)));
    let line = learn::explainer::reading::reading_line(scrolled, max, view_h);
    let expected_current = marks.iter().enumerate().filter(|(_, m)| m.is_some_and(|y| y <= line + 1.)).map(|(i, _)| i).last();
    d.ok(
        "scrolling moves the foot: a higher percent, fewer minutes, the current section under the reading line",
        middle.as_ref().is_some_and(|p| p.fraction > 0.2 && p.fraction < 0.9 && p.seconds_left < total - 30. && p.current.is_some() && p.current == expected_current),
        format!("{middle:?} of {total} s, scrolled {scrolled} of {max}, marks {marks:?}"),
    );
    let furthest = look(view, cx, |p, _| p.explainer_progress_for_test()).map_or(0., |p| p.furthest);
    d.ok("the furthest point read follows the scroll", furthest > 0.2, furthest);
    d.shot("explainer-outline-scrolled", None, cx).await;

    // A real click on an outline row scrolls its heading to the top.
    if let Some(row) = look(view, cx, |p, _| p.outline_row_for_test(6)) {
        click_at(d, row.center(), 1, false, cx).await;
        d.frames(100, cx).await;
    }
    let (scrolled, max, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let marks = look(view, cx, |p, _| p.explainer_marks_for_test());
    let target = marks.get(6).copied().flatten().map(|y| (y - 16.).clamp(0., max));
    let current = look(view, cx, |p, _| p.explainer_position()).and_then(|p| p.current);
    let narrow = look(view, cx, |p, _| p.width.get()) < crate::learn::explainer::reading::OUTLINE_DOCK;
    d.ok("in a narrow pane the outline floats over the page and closes once a heading is chosen", !narrow || !look(view, cx, |p, _| p.reading_chrome_for_test().0), narrow);
    d.ok("a click on an outline entry scrolls to its heading, and it becomes the current one", target.is_some_and(|t| (t - scrolled).abs() < 2.) && current.is_some_and(|c| c >= 6), format!("scrolled {scrolled}, heading at {target:?}, current {current:?}"));

    // A click on the foot's track goes there.
    if let Some(track) = look(view, cx, |p, _| p.reading_track_for_test()) {
        click_at(d, point(track.left() + track.size.width * 0.25, track.center().y), 1, false, cx).await;
    }
    let quarter = look(view, cx, |p, _| p.explainer_position()).map(|p| p.fraction);
    d.ok("a click on the foot's track scrolls the page there", quarter.is_some_and(|f| (f - 0.25).abs() < 0.02), format!("{quarter:?}"));
    d.shot("explainer-foot", None, cx).await;

    // Settings: a larger size and looser lines lay the page out taller; kept.
    with(d, view, cx, |p, _, cx| p.toggle_reading_settings(cx));
    d.frames(120, cx).await;
    d.shot("explainer-settings", None, cx).await;
    // The text at the view's top (its unit, and how far into it the top is, of its height).
    let top_text = |cx: &mut AsyncApp| {
        look(view, cx, |p, _| {
            let state = p.explainer.as_ref()?;
            let top = state.scroll.bounds().top();
            let layer = state.selection.borrow();
            layer.units.iter().find(|(_, u)| u.bounds.bottom() > top + px(1.)).map(|(i, u)| (*i, f32::from((top - u.bounds.top()) / u.bounds.size.height)))
        })
    };
    // Where unit `i` is now, as the same share into it.
    let into_now = |i: usize, cx: &mut AsyncApp| {
        look(view, cx, |p, _| {
            let state = p.explainer.as_ref()?;
            let top = state.scroll.bounds().top();
            let layer = state.selection.borrow();
            layer.units.get(&i).map(|u| f32::from((top - u.bounds.top()) / u.bounds.size.height))
        })
    };
    let (_, before, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let mut held = Vec::new();
    let mut scrolls = vec![before];
    for settings in [
        ReadingSettings { size: 21., ..ReadingSettings::default() },
        ReadingSettings { size: 21., line: LineSpacing::Loose, ..ReadingSettings::default() },
        ReadingSettings { size: 21., line: LineSpacing::Loose, width: crate::learn::explainer::reading::Width::Narrow, ..ReadingSettings::default() },
        ReadingSettings { size: 21., line: LineSpacing::Loose, ..ReadingSettings::default() },
    ] {
        let Some((unit, into)) = top_text(cx) else { continue };
        with(d, view, cx, move |p, _, cx| p.set_reading_settings_for_test(settings, cx));
        // Sampled as it settles and well after: the same text stays at the top.
        let mut drift: f32 = 0.;
        for wait in [1, 3, 12, 40, 120] {
            d.frames(wait, cx).await;
            let now = into_now(unit, cx).unwrap_or(f32::MAX);
            drift = drift.max((now - into).abs());
        }
        held.push((unit, into, drift));
        scrolls.push(look(view, cx, |p, _| p.explainer_scroll_for_test()).map_or(0., |s| s.1));
    }
    let steady = held.len() == 4 && held.iter().all(|(_, _, drift)| *drift < 0.05);
    d.ok(
        "changing the text size, line spacing and width keeps the text that was at the top there, without jumping as the page settles",
        steady && scrolls[1] > scrolls[0] * 1.1 && scrolls[2] > scrolls[1] * 1.05,
        format!("held (unit, into, worst drift) {held:?}; scrolls {scrolls:?}"),
    );
    d.shot("explainer-settings-applied", None, cx).await;
    let kept = crate::learn::explainer::reading::load_settings(vault);
    d.ok("the reading settings are kept for the app", kept.size == 21. && kept.line == LineSpacing::Loose, format!("{kept:?}"));

    // Their buttons toggle: a second click (a real one) closes what the first opened,
    // never closing it on the press and opening it again on the release.
    let mut toggles = Vec::new();
    for (name, at) in [("settings", 0usize), ("outline", 1)] {
        if look(view, cx, |p, _| p.reading_chrome_for_test().1) {
            with(d, view, cx, |p, _, cx| p.toggle_reading_settings(cx));
        }
        if look(view, cx, |p, _| p.reading_chrome_for_test().0) {
            with(d, view, cx, |p, _, cx| p.toggle_explainer_outline(cx));
        }
        d.frames(30, cx).await;
        let button = look(view, cx, |p, _| p.explainer.as_ref().map(|e| if at == 0 { e.reader.settings_button_at.get() } else { e.reader.outline_button_at.get() }));
        let open = |cx: &mut AsyncApp| look(view, cx, |p, _| if at == 0 { p.reading_chrome_for_test().1 } else { p.reading_chrome_for_test().0 });
        let Some(button) = button.filter(|b| b.size.width > px(0.)) else {
            toggles.push((name, None));
            continue;
        };
        click_at(d, button.center(), 1, false, cx).await;
        let first = open(cx);
        click_at(d, button.center(), 1, false, cx).await;
        d.frames(30, cx).await;
        let second = open(cx);
        toggles.push((name, Some((first, second))));
    }
    d.ok("the reading settings and outline buttons toggle: a second real click closes what the first opened", toggles.iter().all(|(_, t)| *t == Some((true, false))), format!("{toggles:?}"));

    // Left at a place and reopened: back there.
    with(d, view, cx, |p, _, cx| p.toggle_reading_settings(cx));
    wheel(d, view, 900., cx).await;
    let (left_at, _, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let left_text = top_text(cx);
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(100, cx).await;
    let saved = crate::learn::explainer::store::load(vault, &path).get(crate::learn::explainer::reading::KEY).cloned();
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    // The first frame that draws the page is already at the place it was left (no frame at the top).
    d.until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0))).await;
    let first_text = top_text(cx);
    let (first_at, _, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    d.frames(250, cx).await;
    let (back_at, _, _) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
    let later_text = top_text(cx);
    let same = |a: Option<(usize, f32)>, b: Option<(usize, f32)>| matches!((a, b), (Some((i, x)), Some((j, y))) if i == j && (x - y).abs() < 0.05);
    let settings = look(view, cx, |p, _| p.reading_chrome_for_test().2);
    d.ok(
        "reopened, the explainer's first frame is where it was left (the same text at the top, no frame at the top first), and it stays there, in the same settings",
        left_at > 100. && same(left_text, first_text) && same(left_text, later_text) && (first_at - left_at).abs() < 2. && (back_at - left_at).abs() < 2. && settings.size == 21.,
        format!("left at {left_at} ({left_text:?}); first frame {first_at} ({first_text:?}); later {back_at} ({later_text:?}); kept {saved:?}"),
    );

    // Back to the defaults for the pictures after.
    with(d, view, cx, |p, _, cx| p.set_reading_settings_for_test(ReadingSettings::default(), cx));
    if look(view, cx, |p, _| p.reading_chrome_for_test().0) {
        with(d, view, cx, |p, _, cx| p.toggle_explainer_outline(cx));
    }
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(100, cx).await;
}

/// Agents' view (`agent.rs`): `view_explainer` and `explainer_figure` called
/// as a chat would, on each of the example lesson's explainers. Each
/// picture is the pane's size and not blank, the page's figures all run,
/// scrolling reaches the end, a stepper and a drag change their figure, the
/// view's window is never visible, and the learner's kept state is unchanged.
pub async fn agent_view(d: &mut Driver, vault: &Path, lesson: &str, files: &[String], broken: Option<&str>, cx: &mut AsyncApp) {
    async fn call(vault: &Path, name: &str, args: Value, cx: &mut AsyncApp) -> crate::app_tools::ToolResult {
        let call = crate::app_tools::Call { name: name.into(), args: crate::app_tools::Args::from_value(&args), vault: vault.to_owned(), chat: None };
        let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
        task.await
    }
    fn image(result: &crate::app_tools::ToolResult) -> Option<image::RgbaImage> {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.decode(&result.images.first()?.data).ok()?;
        image::load_from_memory(&data).ok().map(|i| i.to_rgba8())
    }
    /// Distinct colours among a sample of pixels: a blank picture has one or two.
    fn colours(image: &image::RgbaImage) -> usize {
        let mut seen = std::collections::HashSet::new();
        for (i, p) in image.pixels().enumerate() {
            if i % 97 == 0 {
                seen.insert(p.0);
            }
        }
        seen.len()
    }
    let first = files.first().map(|f| format!("Learning/{lesson}/Content/{f}"));
    let kept_before = first.as_deref().map(|p| crate::learn::explainer::store::load(vault, p));
    let mut stepped = false;
    let mut dragged = false;
    for (i, file) in files.iter().enumerate() {
        let started = std::time::Instant::now();
        let top = call(vault, "view_explainer", json!({ "file": file, "lesson": lesson }), cx).await;
        let ms = started.elapsed().as_millis();
        let picture = image(&top);
        if let Some(p) = &picture {
            let _ = p.save(d.dir.join(format!("agent-view-{}-top.png", i + 1)));
        }
        log::info!("learn: agent view of {file} in {ms} ms:\n{}", top.text);
        d.ok(
            &format!("{file}: view_explainer pictures Learn's view, the pane's size and not blank"),
            top.success && picture.as_ref().is_some_and(|p| (p.width() as f32 - crate::learn::explainer::agent::WIDTH).abs() < 2. && p.height() > 900 && colours(p) > 20),
            format!("{} {:?} colours {:?}", top.text, picture.as_ref().map(|p| (p.width(), p.height())), picture.as_ref().map(colours)),
        );
        let stopped: Vec<&str> = top.text.lines().filter(|l| l.contains("stopped with an error") || l.contains("program failed")).collect();
        let expected = match broken {
            Some(id) => stopped.len() == 1 && stopped[0].contains(id) && stopped[0].contains("broken on purpose"),
            None => stopped.is_empty(),
        };
        d.ok(&format!("{file}: view_explainer lists the outline, and only the figures that stopped"), top.text.contains("Outline") && top.text.contains("(in view)") && expected, &top.text);
        let end = call(vault, "view_explainer", json!({ "file": file, "lesson": lesson, "at": "bottom" }), cx).await;
        if let Some(p) = image(&end) {
            let _ = p.save(d.dir.join(format!("agent-view-{}-end.png", i + 1)));
        }
        d.ok(&format!("{file}: view_explainer at the bottom is at the page's end"), end.success && (end.text.contains("(the end)") || end.text.contains("(the whole page)")), &end.text);
        // A stepper stepped, and a handle dragged, on the first figures that have them.
        let figure_of = |text: &str, what: &str| -> Option<String> {
            text.lines().filter(|l| l.starts_with("- Figure") || l.starts_with("- #")).find(|l| l.contains(what)).and_then(|l| {
                let name = l.trim_start_matches("- ").split(':').next()?.split(" (").next()?.to_owned();
                Some(name)
            })
        };
        if !stepped && let Some(figure) = figure_of(&top.text, "stepper `") {
            let look = call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "fresh": true }), cx).await;
            let next = call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "action": "next" }), cx).await;
            if let Some(p) = image(&next) {
                let _ = p.save(d.dir.join(format!("agent-figure-{}-next.png", i + 1)));
            }
            log::info!("learn: agent figure {figure} of {file}:\n{}\n---\n{}", look.text, next.text);
            let step = |t: &str| t.lines().find(|l| l.contains("stepper `")).map(str::to_owned);
            d.ok(&format!("{file}: explainer_figure steps {figure} forward, with a picture of it"), look.success && next.success && step(&look.text) != step(&next.text) && step(&next.text).is_some_and(|s| s.contains(" 2 of ")) && image(&next).is_some_and(|p| colours(&p) > 10), format!("{:?} → {:?}", step(&look.text), step(&next.text)));
            stepped = true;
        }
        if !dragged && let Some(figure) = figure_of(&top.text, "drag handle") {
            let look = call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "fresh": true }), cx).await;
            let at = look.text.lines().find(|l| l.contains("drag handles")).and_then(|l| {
                let s = l.split(" at (").nth(1)?;
                let (x, rest) = s.split_once(", ")?;
                let y = rest.split(')').next()?;
                Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))
            });
            let (x, y) = at.unwrap_or((100., 100.));
            let moved = call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "action": "drag", "handle": 0, "to": [x - 40., y] }), cx).await;
            if let Some(p) = image(&moved) {
                let _ = p.save(d.dir.join(format!("agent-figure-{}-drag.png", i + 1)));
            }
            log::info!("learn: agent drag {figure} of {file}:\n{}\n---\n{}", look.text, moved.text);
            let readout = |t: &str| t.lines().find(|l| l.starts_with("- readout") || l.contains("drag handles")).map(str::to_owned);
            d.ok(&format!("{file}: explainer_figure drags {figure}'s handle, and the figure changes"), look.success && moved.success && (readout(&look.text) != readout(&moved.text) || look.images.first().map(|i| &i.data) != moved.images.first().map(|i| &i.data)), format!("{:?} → {:?}", readout(&look.text), readout(&moved.text)));
            dragged = true;
        }
    }
    d.ok("explainer_figure stepped a stepper and dragged a handle in the example's figures", stepped && dragged, format!("stepped {stepped}, dragged {dragged}"));
    // Never on screen.
    let window = cx.update(|cx| crate::learn::explainer::agent::window_for_test("", cx));
    let visible = window.and_then(|w| crate::capture::mac::ns_window_of(w, cx)).map(|ns| {
        // SAFETY: a live NSWindow, on the main thread.
        let visible: bool = unsafe { objc2::msg_send![&*ns, isVisible] };
        visible
    });
    d.ok("the agents' view window is never visible", visible == Some(false), format!("{visible:?}"));
    // The learner's state untouched.
    let kept_after = first.as_deref().map(|p| crate::learn::explainer::store::load(vault, p));
    d.ok("the agents' view keeps nothing of the learner's (place, ticks, watches)", kept_before == kept_after, format!("{kept_before:?} → {kept_after:?}"));
}

/// A page for the agents' view in the base run: a stepper, a handle to
/// drag, a figure that stops on purpose, and enough text to scroll.
fn agent_page() -> String {
    let filler: String = (0..6).map(|i| format!("<p>Paragraph {i} of the long section, so the page is taller than the view. The chain rule multiplies a local derivative by the upstream gradient, one node at a time, from the output back to every input.</p>\n")).collect();
    format!(r##"<!doctype html>
<meta charset="utf-8">
<title>Agent view</title>
<script src="explainer.js"></script>
<header><p class="kicker">Check</p><h1>Agent view</h1><p class="byline">Steps, a drag and a stop.</p></header>
<section id="stepping"><h2>Stepping</h2>
<p>A figure stepped with Back and Next.</p>
<figure id="fig-step"><script>
figure({{ width: 300, height: 60 }}, f => {{
  const s = f.stepper(4);
  return () => {{
    f.rect(10, 10, 60 * (s.value + 1), 30, {{ fill: 'blue-soft' }});
    f.readout(`step ${{s.value + 1}}`);
  }};
}});
</script><figcaption>A stepper.</figcaption></figure>
</section>
<section id="dragging"><h2>Dragging</h2>
<p>A point dragged along a line.</p>
<figure id="fig-drag"><script>
figure({{ width: 300, height: 80 }}, f => {{
  let x = 150;
  return () => {{
    f.line(10, 40, 290, 40, {{ stroke: 'muted' }});
    f.circle(x, 40, 8, {{ fill: 'pink', drag: px => {{ x = Math.max(10, Math.min(290, px)); }} }});
    f.readout(`x ${{Math.round(x)}}`);
  }};
}});
</script><figcaption>A handle.</figcaption></figure>
</section>
<section id="broken"><h2>Broken</h2>
<figure id="fig-broken"><script>
figure({{ width: 200, height: 40 }}, f => () => {{ throw new Error('broken on purpose'); }});
</script><figcaption>A figure that stops.</figcaption></figure>
</section>
<section id="long"><h2>A long section</h2>
{filler}</section>
"##)
}

/// The agents' view in the base run, on [`agent_page`].
pub async fn agent_view_page(d: &mut Driver, vault: &Path, lesson: &str, cx: &mut AsyncApp) {
    let content = vault.join("Learning").join(lesson).join("Content");
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Agent view.html"), agent_page());
    agent_view(d, vault, lesson, &["Agent view.html".to_owned()], Some("fig-broken"), cx).await;
}
