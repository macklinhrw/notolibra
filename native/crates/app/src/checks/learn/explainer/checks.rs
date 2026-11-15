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

use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::learn::explainer::engine::{Control, Frame};

pub(super) fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

pub(super) fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

pub(super) fn mouse(d: &Driver, event: PlatformInput, cx: &mut AsyncApp) {
    d.with_window(cx, |window, cx| {
        window.dispatch_event(event, cx);
    });
    d.draw();
}

/// A press and release at `at` (in process, no window-server events).
pub async fn click_at(d: &Driver, at: Point<Pixels>, clicks: usize, shift: bool, cx: &mut AsyncApp) {
    let modifiers = Modifiers { shift, ..Modifiers::default() };
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count: clicks,
            first_mouse: false,
        }),
        cx,
    );
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: clicks }), cx);
    d.frames(60, cx).await;
}

/// Presses at `from`, drags through `steps` to `to`, and lets go.
pub async fn drag(d: &Driver, from: Point<Pixels>, to: Point<Pixels>, steps: usize, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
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
        Some(f) => {
            json!({ "readout": f.readout, "controls": f.controls.iter().map(summary).collect::<Vec<_>>(), "error": f.error.as_ref().map(|e| e.lines().next().unwrap_or("").to_owned()), "shapes": f.shapes.len() })
        }
        None => Value::Null,
    }
}

pub(super) fn frame_at(view: &Entity<LearnPane>, place: usize, cx: &mut AsyncApp) -> Option<Frame> {
    look(view, cx, |p, _| p.explainer_frames_for_test().get(place).cloned().flatten())
}

/// Every interactive figure of the open explainer driven, each action and
/// what the figure showed after it appended to `log`. Gives (figures
/// driven, actions, figures that stopped).
pub async fn drive_figures(
    d: &mut Driver,
    view: &Entity<LearnPane>,
    file: &str,
    log: &mut Vec<Value>,
    cx: &mut AsyncApp,
) -> (usize, usize, Vec<String>) {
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
                    let centre = crate::learn::explainer::paint::handle_centres(&shapes)
                        .get(action["handle"].as_u64().unwrap_or(0) as usize)
                        .map(|(_, x, y)| (*x, *y));
                    let f = centre.unwrap_or((-1000., -1000.));
                    let t = (f.0 + action["by"][0].as_f64().unwrap_or(0.) as f32, f.1 + action["by"][1].as_f64().unwrap_or(0.) as f32);
                    action["from"] = json!([f.0, f.1]);
                    action["to"] = json!([t.0, t.1]);
                    if let Some(handle) = crate::learn::explainer::paint::handle_at(&shapes, f.0, f.1, 3.) {
                        with(d, view, cx, |p, _, cx| p.explainer_grab(place, handle, None, cx));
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
    let lists: Vec<String> =
        look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.ticks.borrow().keys().cloned().collect()).unwrap_or_default());
    let mut lists = lists;
    lists.sort();
    let mut made = 0;
    for list in lists {
        for _ in 0..2 {
            with(d, view, cx, |p, _, cx| p.toggle_explainer_tick(&list, 0, cx));
            d.frames(40, cx).await;
            made += 1;
            let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
            let shown: serde_json::Map<String, Value> =
                frames.iter().enumerate().filter_map(|(i, f)| f.as_ref().map(|f| (i.to_string(), snapshot(Some(f))))).collect();
            let ticks = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.ticks.borrow().get(&list).cloned()));
            log.push(
                json!({ "file": file, "fig": null, "action": { "k": "tick", "list": list, "item": 0, "ticks": ticks }, "frames": shown }),
            );
        }
    }
    made
}

/// Scrolls the explainer so a window y is in view; gives how far it moved.
pub(super) async fn reveal(d: &Driver, view: &Entity<LearnPane>, y: Pixels, cx: &mut AsyncApp) -> f32 {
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
    let value = |cx: &mut AsyncApp| {
        frame_at(view, place, cx).and_then(|f| {
            f.controls.iter().find_map(|c| if let Control::Stepper { id: i, value, .. } = c { (*i == id).then_some(*value) } else { None })
        })
    };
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
    d.ok(
        &format!("{file}: clicking a stepper's Next and Back (real clicks) steps it on and back"),
        next.is_some() && after == Some(before + 1.) && back_to == Some(before),
        format!("{before} → {after:?} → {back_to:?}, buttons at {next:?} {back:?}"),
    );
}

/// A real drag of a figure's handle through the window.
pub async fn drag_handle(d: &mut Driver, view: &Entity<LearnPane>, file: &str, cx: &mut AsyncApp) {
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let Some((place, (_, x, y))) = frames
        .iter()
        .enumerate()
        .find_map(|(i, f)| crate::learn::explainer::paint::handle_centres(&f.as_ref()?.shapes).into_iter().next().map(|h| (i, h)))
    else {
        return;
    };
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
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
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
    let changed = before.as_ref().map(|f| (&f.readout, f.shapes.len())) != after.as_ref().map(|f| (&f.readout, f.shapes.len()))
        || before.as_ref().map(|f| serde_json::to_string(&f.shapes).unwrap_or_default())
            != after.as_ref().map(|f| serde_json::to_string(&f.shapes).unwrap_or_default());
    let (last, longest) = look(view, cx, |p, _| p.explainer.as_ref().map_or((0., 0.), |e| e.live.render_ms.get()));
    log::info!(
        "learn: {file}: a drag's move, handled and drawn: median {median:.1} ms, worst {worst:.1} ms of {steps}; the page's render {last:.1} ms (longest {longest:.1} ms)"
    );
    d.shot("explainer-dragged", None, cx).await;
    d.ok(
        &format!("{file}: dragging a handle (a real drag) redraws its figure from the drag, then lets go"),
        changed && frames_after > frames_before + 2 && released,
        format!(
            "{} frames, changed {changed}, released {released}, readout {:?}",
            frames_after - frames_before,
            after.as_ref().and_then(|f| f.readout.clone())
        ),
    );
}

/// A window point for a place in a figure's drawing.
pub(super) fn drawing_point(view: &Entity<LearnPane>, place: usize, x: f32, y: f32, cx: &mut AsyncApp) -> Option<Point<Pixels>> {
    let (origin, scale) = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.drawings.borrow().get(&place).copied()))?;
    Some(point(origin.x + px(x * scale), origin.y + px(y * scale)))
}

/// The window's pixel at a window point, as (r, g, b).
fn pixel_at(d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp) -> Option<[u8; 3]> {
    let (image, scale) = d.with_window(cx, |window, _| (window.render_to_image(), window.scale_factor()))?;
    let image = image.ok()?;
    let (x, y) = ((f32::from(at.x) * scale) as u32, (f32::from(at.y) * scale) as u32);
    (x < image.width() && y < image.height()).then(|| {
        let p = image.get_pixel(x, y);
        [p[0], p[1], p[2]]
    })
}

fn far(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.iter().zip(b).map(|(x, y)| (*x as i32 - y as i32).unsigned_abs()).sum()
}

/// Every shape of a frame, groups' children after their group.
pub(super) fn flat(shapes: &[Value]) -> Vec<&Value> {
    let mut out = Vec::new();
    for shape in shapes {
        out.push(shape);
        if let Some(children) = shape.get("children").and_then(Value::as_array) {
            out.extend(flat(children));
        }
    }
    out
}

/// Format version 4's sampler (docs/learn-visuals.md, phase 1): the page
/// the browser's check draws too, drawn here and acted on through the
/// window: colours, paints, clips, transforms, pictures, labels, markers,
/// and click, hover, wheel and tooltips.
pub async fn sampler_v4(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    use crate::learn::explainer::paint::target_centres;
    // The rasterizer alone.
    for (what, held) in crate::learn::explainer::sprite::raster_checks() {
        d.ok(&format!("sprites: {what}"), held, "");
    }
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Version 4.html"), learn::explainer::V4_SAMPLER);
    // The vault's picture: two red and two blue pixels.
    let mut picture = image::RgbaImage::new(2, 2);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        *pixel = if (x + y) % 2 == 0 { image::Rgba([230, 40, 40, 255]) } else { image::Rgba([40, 40, 230, 255]) };
    }
    let _ = picture.save(content.join("pixel.png"));
    let path = format!("{folder}/Version 4.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 + r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(300, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "v4: the sampler draws in the format (no problems), both figures mounted",
        loaded && report.as_ref().is_some_and(|r| r.programs == 2 && r.mounted == 2 && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    let readout = |cx: &mut AsyncApp, place: usize| frame_at(view, place, cx).and_then(|f| f.readout).unwrap_or_default();

    // ----- the frames
    let Some(paint) = frame_at(view, 0, cx) else {
        d.ok("v4: the paint figure has a frame", false, "");
        return;
    };
    let shapes = flat(&paint.shapes);
    let style = |shape: &Value, key: &str| shape.get("s").and_then(|s| s.get(key)).cloned().unwrap_or(Value::Null);
    let kind = |shape: &Value| shape.get("k").and_then(Value::as_str).unwrap_or("").to_owned();
    let gradient = shapes.iter().find(|s| style(s, "fill").get("k").and_then(Value::as_str) == Some("linear"));
    let stops = gradient.map(|s| style(s, "fill")["stops"].clone()).unwrap_or_default();
    d.ok(
        "v4: a gradient is a paint with computed stops, on a shape with the depth shadow and a shade for its stroke",
        gradient.is_some_and(|s| {
            style(s, "shadow") == json!(true) && style(s, "stroke").as_str().is_some_and(|c| c.starts_with('#') && c.len() == 7)
        }) && stops.as_array().is_some_and(|s| s.len() == 2 && s[1][1].as_str().is_some_and(|c| c.len() == 9 && c.ends_with("33"))),
        format!("{gradient:?}"),
    );
    let radial = shapes.iter().any(|s| style(s, "fill")["k"] == json!("radial"));
    let hatch = shapes.iter().find(|s| style(s, "fill")["k"] == json!("hatch")).map(|s| style(s, "fill"));
    d.ok(
        "v4: a radial gradient and a hatch are paints",
        radial
            && hatch.as_ref().is_some_and(|h| {
                h["angle"] == json!(45) && h["gap"] == json!(8) && h["stroke"].as_str().is_some_and(|c| c.starts_with('#'))
            }),
        format!("{hatch:?}"),
    );
    let clipped = shapes.iter().find(|s| s.get("clip").is_some_and(Value::is_object));
    d.ok(
        "v4: a group carries its clip and its children",
        clipped.is_some_and(|g| g["clip"]["circle"] == json!([100, 190, 30]) && g["children"].as_array().is_some_and(|c| c.len() == 2)),
        format!("{:?}", clipped.map(|g| &g["clip"])),
    );
    let turned = shapes.iter().find(|s| s.get("matrix").is_some_and(Value::is_array)).map(|g| g["matrix"].clone());
    d.ok(
        "v4: a group's transform is one matrix (none carries version 3's transform)",
        turned.as_ref().is_some_and(|m| m.as_array().is_some_and(|m| m.len() == 6 && m[1].as_f64().is_some_and(|b| b.abs() > 0.1)))
            && !shapes.iter().any(|s| s.get("transform").is_some()),
        format!("{turned:?}"),
    );
    let images: Vec<&&Value> = shapes.iter().filter(|s| kind(s) == "image").collect();
    d.ok(
        "v4: a data picture carries its pixels (sharp), a vault picture its path and tooltip",
        images.len() == 2
            && images[0]["pixels"]["width"] == json!(4)
            && images[0]["pixels"]["rgba"].as_str().is_some_and(|b| b.len() == 88)
            && images[0]["smooth"] == json!(false)
            && images[1]["src"] == json!("pixel.png")
            && images[1]["title"] == json!("A picture from the vault"),
        format!("{:?}", images.iter().map(|i| (&i["src"], &i["pixels"]["width"], &i["smooth"])).collect::<Vec<_>>()),
    );
    let fills: Vec<String> =
        shapes.iter().filter(|s| kind(s) == "rect").filter_map(|s| style(s, "fill").as_str().map(str::to_owned)).collect();
    let shades: Vec<&String> = fills.iter().filter(|f| f.starts_with('#')).collect();
    d.ok(
        "v4: shades and opacity are computed colours; a hue's plain name stays its name",
        shades.len() == 3 && shades.iter().any(|f| f.len() == 9) && fills.iter().any(|f| f == "red") && fills.iter().any(|f| f == "green"),
        format!("{fills:?}"),
    );
    let spaced = shapes.iter().find(|s| style(s, "spacing") == json!(3));
    d.ok(
        "v4: letter-spacing reaches the frame, on text in a computed colour",
        spaced.is_some_and(|s| style(s, "fill").as_str().is_some_and(|c| c.starts_with('#') && c.len() == 9)),
        format!("{spaced:?}"),
    );

    let Some(act) = frame_at(view, 1, cx) else {
        d.ok("v4: the acting figure has a frame", false, "");
        return;
    };
    let act_shapes = flat(&act.shapes);
    let heads = act_shapes.iter().filter(|s| kind(s) == "polygon").count();
    let dot = act_shapes.iter().any(|s| kind(s) == "circle" && s["r"].as_f64().is_some_and(|r| r < 6.));
    let curve = act_shapes.iter().find(|s| kind(s) == "path");
    d.ok(
        "v4: markers are drawn from shapes (two arrowheads and a dot), the curve short of its head and keeping its dash offset",
        heads == 2
            && dot
            && curve.is_some_and(|c| style(c, "dashoffset") == json!(3) && c["d"].as_str().is_some_and(|d| !d.ends_with("380,140"))),
        format!("{heads} heads, dot {dot}, {:?}", curve.map(|c| &c["d"])),
    );
    let label = act_shapes.iter().find(|s| kind(s) == "label");
    let label_box = act_shapes.iter().rev().find(|s| kind(s) == "rect" && style(s, "fill") == json!("none"));
    d.ok(
        "v4: a label carries its HTML and anchor, and the engine was told its box (wrapped to its width, tall enough for a fraction)",
        label.is_some_and(|l| {
            l["html"].as_str().is_some_and(|h| h.contains("$\\frac")) && l["anchor"] == json!([0.5, 0.5]) && l["width"] == json!(170)
        }) && label_box.is_some_and(|b| b["w"] == json!(178) && b["h"].as_f64().is_some_and(|h| h > 30.)),
        format!("{label:?} box {:?}", label_box.map(|b| (&b["w"], &b["h"]))),
    );
    d.ok(
        "v4: a textbox wraps plain text to lines",
        readout(cx, 1).contains("textbox 30 high") || readout(cx, 1).contains("textbox 45 high"),
        readout(cx, 1),
    );
    let handlers = (
        target_centres(&act.shapes, "click").len(),
        target_centres(&act.shapes, "hover").len(),
        target_centres(&act.shapes, "wheel").len(),
        target_centres(&act.shapes, "title").len(),
    );
    d.ok("v4: click, hover, wheel and title each make a hit target", handlers == (1, 1, 1, 1), format!("{handlers:?}"));

    // ----- sprites: made once, by content, and painted
    let settled = d.until(5000, cx, |cx| look(view, cx, |p, _| p.explainer_sprites_for_test()).2 == 0).await.is_some();
    d.frames(200, cx).await;
    let (made, ready, pending) = look(view, cx, |p, _| p.explainer_sprites_for_test());
    // The gradient box, the radial circle, the hatch, the clipped box, the two pictures.
    d.ok(
        "v4: sprites are made for the paints, the clip and the pictures (the vault's picture off the UI thread)",
        settled && made == 6 && ready == 6 && pending == 0,
        format!("made {made}, ready {ready}, pending {pending}"),
    );
    d.frames(400, cx).await;
    let again = look(view, cx, |p, _| p.explainer_sprites_for_test());
    d.ok("v4: sprites are kept by content: drawing the page again makes none", again == (made, ready, 0), format!("{again:?}"));
    if let Some(top) = drawing_point(view, 0, 100., 30., cx) {
        reveal(d, view, top.y, cx).await;
    }
    d.frames(120, cx).await;
    let sample = |d: &Driver, x: f32, y: f32, cx: &mut AsyncApp| drawing_point(view, 0, x, y, cx).and_then(|at| pixel_at(d, at, cx));
    let (top, bottom, outside) = (sample(d, 100., 30., cx), sample(d, 100., 120., cx), sample(d, 195., 10., cx));
    d.ok(
        "v4: the gradient is painted: its top and bottom differ, and from the card",
        matches!((top, bottom, outside), (Some(t), Some(b), Some(o)) if far(t, b) > 60 && far(t, o) > 60),
        format!("{top:?} {bottom:?} card {outside:?}"),
    );
    let (inside, cut) = (sample(d, 100., 172., cx), sample(d, 50., 190., cx));
    d.ok(
        "v4: the clip is painted: green inside the circle, the card outside it",
        matches!((inside, cut, outside), (Some(i), Some(c), Some(o)) if i[1] > i[0] + 40 && i[1] > i[2] + 40 && far(c, o) < 24),
        format!("{inside:?} {cut:?}"),
    );
    let (cell_a, cell_b) = (sample(d, 396., 168., cx), sample(d, 492., 216., cx));
    d.ok(
        "v4: the data picture is painted through its scale (Viridis: dark violet to yellow)",
        matches!((cell_a, cell_b), (Some(a), Some(b)) if a[2] > a[1] && b[0] > 200 && b[1] > 180 && b[2] < 120),
        format!("{cell_a:?} {cell_b:?}"),
    );
    let (red, blue) = (sample(d, 546., 176., cx), sample(d, 578., 176., cx));
    d.ok(
        "v4: the vault's picture is painted, its pixels sharp",
        matches!((red, blue), (Some(r), Some(b)) if r[0] > 180 && r[2] < 90 && b[2] > 180 && b[0] < 90),
        format!("{red:?} {blue:?}"),
    );
    d.shot("explainer-v4-paints", None, cx).await;

    // ----- interaction, through the window
    let centre = |cx: &mut AsyncApp, key: &str| {
        frame_at(view, 1, cx).and_then(|f| target_centres(&f.shapes, key).into_iter().next()).map(|(_, x, y)| (x, y))
    };
    if let Some(at) = drawing_point(view, 1, 90., 60., cx) {
        reveal(d, view, at.y, cx).await;
    }
    d.frames(120, cx).await;
    let at = |cx: &mut AsyncApp, (x, y): (f32, f32)| drawing_point(view, 1, x, y, cx);
    let modifiers = Modifiers::default();
    let paint_before = frame_at(view, 0, cx).map(|f| f.shapes.clone());
    // A click.
    let click = centre(cx, "click").and_then(|c| at(cx, c));
    if let Some(p) = click {
        click_at(d, p, 1, false, cx).await;
    }
    d.ok(
        "v4: a click on a shape with `click` (a real press and release) runs it and redraws",
        click.is_some() && readout(cx, 1).starts_with("clicks 1 "),
        readout(cx, 1),
    );
    // A press that moves away isn't a click.
    if let Some(p) = click {
        drag(d, p, point(p.x + px(40.), p.y + px(30.)), 4, cx).await;
    }
    d.ok("v4: a press dragged away isn't a click", readout(cx, 1).starts_with("clicks 1 "), readout(cx, 1));
    // The tooltip, while the pointer rests on the titled shape.
    if let Some(p) = click {
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: point(p.x, p.y + px(90.)), pressed_button: None, modifiers }), cx);
        d.frames(30, cx).await;
    }
    let tip = look(view, cx, |p, _| p.explainer_tip_for_test());
    if let Some(p) = click {
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers }), cx);
        d.frames(60, cx).await;
    }
    let shown = look(view, cx, |p, _| p.explainer_tip_for_test());
    d.shot("explainer-v4-tooltip", None, cx).await;
    // Hover: told where the pointer is, then that it left.
    let hover = centre(cx, "hover").and_then(|c| at(cx, c));
    let mut hover_ms = Vec::new();
    if let Some(p) = hover {
        for i in 0..12 {
            let started = std::time::Instant::now();
            mouse(
                d,
                PlatformInput::MouseMove(MouseMoveEvent { position: point(p.x + px(i as f32), p.y), pressed_button: None, modifiers }),
                cx,
            );
            hover_ms.push(started.elapsed().as_secs_f32() * 1000.);
            d.frames(4, cx).await;
        }
    }
    d.frames(60, cx).await;
    let over = readout(cx, 1);
    let gone = look(view, cx, |p, _| p.explainer_tip_for_test());
    d.ok(
        "v4: a shape's `title` shows beside the pointer while it's over the shape, and goes when it leaves",
        tip.is_none() && shown.as_deref() == Some("Press to count") && gone.is_none(),
        format!("{tip:?} → {shown:?} → {gone:?}"),
    );
    if let Some(p) = hover {
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: point(p.x, p.y + px(70.)), pressed_button: None, modifiers }), cx);
        d.frames(60, cx).await;
    }
    let left = readout(cx, 1);
    hover_ms.sort_by(f32::total_cmp);
    let median = hover_ms.get(hover_ms.len() / 2).copied().unwrap_or(0.);
    log::info!(
        "learn: v4: a hover's move, handled and drawn: median {median:.1} ms, worst {:.1} ms of {}",
        hover_ms.last().copied().unwrap_or(0.),
        hover_ms.len()
    );
    d.ok(
        "v4: `hover` is told where the pointer is over its shape, and that it left",
        hover.is_some() && over.contains("over yes") && left.contains("over no"),
        format!("{over:?} → {left:?}"),
    );
    let paint_after = frame_at(view, 0, cx).map(|f| f.shapes.clone());
    d.ok(
        "v4: only the figure under the pointer draws again (the other keeps its frame)",
        matches!((&paint_before, &paint_after), (Some(a), Some(b)) if std::rc::Rc::ptr_eq(a, b)),
        "",
    );
    // The wheel: the shape's, not the page's.
    let wheel = centre(cx, "wheel").and_then(|c| at(cx, c));
    let scroll_before = look(view, cx, |p, _| p.explainer_scroll_for_test()).map(|s| s.0);
    if let Some(p) = wheel {
        mouse(
            d,
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: p,
                delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
                modifiers,
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
        d.frames(60, cx).await;
    }
    let scroll_held = look(view, cx, |p, _| p.explainer_scroll_for_test()).map(|s| s.0);
    let zoomed = readout(cx, 1);
    if let Some(p) = hover {
        mouse(
            d,
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: p,
                delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
                modifiers,
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
        d.frames(60, cx).await;
    }
    let scroll_after = look(view, cx, |p, _| p.explainer_scroll_for_test()).map(|s| s.0);
    d.ok(
        "v4: a wheel over a shape with `wheel` is the shape's (the page stays); elsewhere the page scrolls",
        wheel.is_some() && zoomed.contains("zoom 0.5") && scroll_before == scroll_held && scroll_after != scroll_held,
        format!("{zoomed:?}, scrolled {scroll_before:?} → {scroll_held:?} → {scroll_after:?}"),
    );
    d.shot("explainer-v4-acted", None, cx).await;

    // ----- a theme change: the engine computes its colours again, static figures too
    let shade = |cx: &mut AsyncApp| {
        frame_at(view, 0, cx)
            .map(|f| {
                flat(&f.shapes)
                    .iter()
                    .filter_map(|s| {
                        s.get("s")
                            .and_then(|s| s.get("fill"))
                            .and_then(Value::as_str)
                            .filter(|c| c.starts_with('#') && c.len() == 9)
                            .map(str::to_owned)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let grid = |cx: &mut AsyncApp| {
        frame_at(view, 0, cx).and_then(|f| flat(&f.shapes).iter().find_map(|s| s["pixels"]["rgba"].as_str().map(str::to_owned)))
    };
    let (shade_before, grid_before, made_before) = (shade(cx), grid(cx), look(view, cx, |p, _| p.explainer_sprites_for_test()).0);
    let original = cx.update(|cx| ui::theme(cx).clone());
    let mut other = original.clone();
    other.name = "Check".into();
    std::mem::swap(&mut other.colors.background, &mut other.colors.foreground);
    cx.update(|cx| ui::set_theme(other, cx));
    d.frames(400, cx).await;
    let (shade_after, grid_after, made_after) = (shade(cx), grid(cx), look(view, cx, |p, _| p.explainer_sprites_for_test()).0);
    cx.update(|cx| ui::set_theme(original, cx));
    d.frames(400, cx).await;
    let shade_back = shade(cx);
    d.ok(
        "v4: a theme change redraws the figures: a static figure's computed colours follow, its sprites are made again, and they come back with the theme",
        !shade_before.is_empty() && shade_after != shade_before && shade_back == shade_before && grid_before == grid_after && made_after > made_before,
        format!("{shade_before:?} → {shade_after:?} → {shade_back:?}; sprites {made_before} → {made_after}"),
    );
    pictures(vault, &path, "v4", &[], cx).await;

    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(60, cx).await;
}

/// The window's picture (gpui's scene), and its pixels a point.
fn window_picture(d: &Driver, cx: &mut AsyncApp) -> Option<(image::RgbaImage, f32)> {
    let (image, scale) = d.with_window(cx, |window, _| (window.render_to_image(), window.scale_factor()))?;
    Some((image.ok()?, scale))
}

/// What a picture shows in `bounds` (window points; `scale` pixels a point),
/// sampled on a grid: distinct colours, pixels much bluer than red, and all of them as one number.
fn region(image: &image::RgbaImage, scale: f32, bounds: Bounds<Pixels>) -> (usize, usize, u64) {
    use std::hash::{Hash, Hasher};
    let mut seen = std::collections::HashSet::new();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut blue = 0;
    let (columns, rows) = (64, 40);
    for row in 0..rows {
        for column in 0..columns {
            let x = (f32::from(bounds.origin.x) + f32::from(bounds.size.width) * (column as f32 + 0.5) / columns as f32) * scale;
            let y = (f32::from(bounds.origin.y) + f32::from(bounds.size.height) * (row as f32 + 0.5) / rows as f32) * scale;
            if x < 0. || y < 0. || x as u32 >= image.width() || y as u32 >= image.height() {
                continue;
            }
            let p = image.get_pixel(x as u32, y as u32).0;
            seen.insert([p[0], p[1], p[2]]);
            [p[0], p[1], p[2]].hash(&mut hasher);
            if p[2] as i32 > p[0] as i32 + 50 {
                blue += 1;
            }
        }
    }
    (seen.len(), blue, hasher.finish())
}

pub(super) async fn tool_call(vault: &Path, name: &str, args: Value, cx: &mut AsyncApp) -> crate::app_tools::ToolResult {
    let call =
        crate::app_tools::Call { name: name.into(), args: crate::app_tools::Args::from_value(&args), vault: vault.to_owned(), chat: None };
    let task = cx.update(|cx| crate::app_tools::host::run(call, cx));
    task.await
}

pub(super) fn tool_image(result: &crate::app_tools::ToolResult) -> Option<image::RgbaImage> {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.decode(&result.images.first()?.data).ok()?;
    image::load_from_memory(&data).ok().map(|i| i.to_rgba8())
}

/// One real drag across a figure's scene, each move timed: the moves' and
/// the pictures' times (ms, sorted) for the moves the window drew after (a
/// window that isn't the active one, as the check's, is held to 30 frames a
/// second until moves come fast: its first few aren't drawn), whether the
/// picture shown was the newest frame's after each of those, and whether
/// there was always one.
async fn orbit(
    d: &Driver,
    view: &Entity<LearnPane>,
    place: usize,
    from: Point<Pixels>,
    by: (f32, f32),
    steps: usize,
    cx: &mut AsyncApp,
) -> (Vec<f32>, Vec<f32>, bool, bool) {
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }), cx);
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    d.frames(20, cx).await;
    let (mut moves, mut renders, mut together, mut never_blank) = (Vec::new(), Vec::new(), true, true);
    let mut paints = look(view, cx, |p, _| p.explainer_scenes_for_test(place)).unwrap_or_default().0.paints;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let position = point(from.x + px(by.0 * t), from.y + px(by.1 * t));
        let at = std::time::Instant::now();
        mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers }), cx);
        let took = at.elapsed().as_secs_f32() * 1000.;
        let (made, shown) = look(view, cx, |p, _| p.explainer_scenes_for_test(place)).unwrap_or_default();
        never_blank &= shown.is_some_and(|(_, _, pictures)| pictures == 1);
        if made.paints > paints {
            paints = made.paints;
            moves.push(took);
            renders.push(made.interactive_ms);
            together &= shown.is_some_and(|(newest, _, _)| newest);
        }
        d.wait(4, cx).await;
    }
    let to = point(from.x + px(by.0), from.y + px(by.1));
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }), cx);
    moves.sort_by(f32::total_cmp);
    renders.sort_by(f32::total_cmp);
    (moves, renders, together, never_blank)
}

/// Format version 4's 3D (docs/learn-visuals.md, phase 2; docs/learn-explainer-native.md
/// → 3D): the 3D sampler drawn and acted on through the window: a Three.js
/// scene and Plotly's surface and scatter3d as pictures from the `scene3d`
/// crate, turned by a real drag (timed), zoomed by a pinch and a ⌘-wheel
/// while a plain wheel scrolls the page, clicked and hovered, recoloured by
/// a theme change, drawn off the UI thread without a blank, and pictured
/// for agents. `NOTOLIBRA_LEARN_ONLY=3d` runs it alone.
pub async fn sampler_3d(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Version 4 in 3D.html"), learn::explainer::V4_3D_SAMPLER);
    let _ = learn::explainer::install_runtime(&content);
    // The vault's index hears of the new files before the page opens (a change to an open page runs it again).
    d.frames(700, cx).await;
    let path = format!("{folder}/Version 4 in 3D.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(300, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "3d: the sampler draws in the format (no problems), its three figures mounted",
        loaded && report.as_ref().is_some_and(|r| r.programs == 3 && r.mounted == 3 && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    let scene_of = |cx: &mut AsyncApp, place: usize| {
        frame_at(view, place, cx).and_then(|f| f.shapes.iter().find(|s| s["k"] == json!("scene3d")).cloned())
    };
    let readout = |cx: &mut AsyncApp| frame_at(view, 0, cx).and_then(|f| f.readout).unwrap_or_default();
    let distance = |cx: &mut AsyncApp| readout(cx).split(' ').nth(1).and_then(|n| n.replace('−', "-").parse::<f32>().ok());
    let stats = |cx: &mut AsyncApp, place: usize| look(view, cx, |p, _| p.explainer_scenes_for_test(place)).unwrap_or_default();

    // ----- the frames
    let Some(scene) = scene_of(cx, 0) else {
        d.ok("3d: the Three.js figure has a scene", false, format!("{:?}", frame_at(view, 0, cx).map(|f| (f.error, f.shapes.len()))));
        return;
    };
    let kinds: Vec<&str> = scene["objects"].as_array().into_iter().flatten().filter_map(|o| o["kind"].as_str()).collect();
    let count = |kind: &str| kinds.iter().filter(|k| **k == kind).count();
    let seen_through = scene["objects"].as_array().into_iter().flatten().filter(|o| o["opacity"].as_f64().is_some_and(|a| a < 1.)).count();
    d.ok(
        "3d: f.three's scene is one `scene3d` shape: three meshes (one seen through), a line, points and the axes, with its camera",
        (count("mesh"), count("lines"), count("points"), count("segments"), seen_through) == (3, 1, 1, 1, 1)
            && scene["camera"]["position"] == json!([4, 3, 5])
            && scene["camera"]["target"] == json!([0, 0.5, 0])
            && scene["view"].as_array().is_some_and(|m| m.len() == 16),
        format!("{kinds:?}, {seen_through} seen through, camera {}", scene["camera"]),
    );
    d.ok(
        "3d: f.orbit makes the scene a drag handle that zooms by a pinch; the page's click and hover ride along",
        scene["drag"].is_string()
            && scene["wheel"].is_string()
            && scene["wheelMode"] == json!("pinch")
            && scene["click"].is_string()
            && scene["hover"].is_string()
            && scene["cursor"] == json!("grab"),
        format!("{:?}", [&scene["drag"], &scene["wheel"], &scene["wheelMode"], &scene["click"], &scene["hover"], &scene["cursor"]]),
    );
    let (surface, scatter) = (scene_of(cx, 1), scene_of(cx, 2));
    let has = |scene: &Option<Value>, kind: &str| {
        scene.as_ref().is_some_and(|s| s["objects"].as_array().is_some_and(|o| o.iter().any(|o| o["kind"] == json!(kind))))
    };
    d.ok(
        "3d: Plotly's surface is a mesh in boxed axes, its scatter3d lines and points; both orbit",
        has(&surface, "mesh")
            && has(&surface, "segments")
            && has(&scatter, "points")
            && (has(&scatter, "lines") || has(&scatter, "segments"))
            && surface.as_ref().is_some_and(|s| s["drag"].is_string() && s["wheelMode"] == json!("pinch")),
        format!(
            "{:?} {:?}",
            surface.as_ref().map(|s| s["objects"].as_array().map(Vec::len)),
            scatter.as_ref().map(|s| s["objects"].as_array().map(Vec::len))
        ),
    );

    // ----- pictures: made from geometry fetched once, at rest once settled, and painted
    let buffers: usize = [&Some(scene.clone()), &surface, &scatter]
        .iter()
        .map(|s| {
            s.as_ref()
                .and_then(|s| s["objects"].as_array())
                .map_or(0, |o| o.iter().filter_map(|o| o["geometry"].as_str()).collect::<std::collections::HashSet<_>>().len())
        })
        .sum();
    let drawn = |cx: &mut AsyncApp, place: usize| {
        look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.drawings.borrow().get(&place).copied()))
    };
    // Scenes are drawn when their figure comes into view: the last one further down the page.
    let mut at_rest = d.until(5000, cx, |cx| stats(cx, 0).1 == Some((true, true, 1))).await.is_some();
    for place in [2, 1] {
        if let Some((origin, scale)) = drawn(cx, place) {
            reveal(d, view, origin.y + px(200. * scale), cx).await;
        }
        at_rest &= d.until(5000, cx, |cx| stats(cx, place).1 == Some((true, true, 1))).await.is_some();
    }
    let first = stats(cx, 0).0;
    d.ok(
        "3d: each scene has a picture of its newest frame, at rest (antialiased) once still",
        at_rest,
        format!("{:?}", (0..3).map(|place| stats(cx, place).1).collect::<Vec<_>>()),
    );
    // Once for each time the page ran (read again if the vault's index told of its file after it opened).
    d.ok(
        "3d: every buffer the scenes name was fetched from the engine once, and prepared",
        (first.fetched == buffers || first.fetched == 2 * buffers) && first.prepared == buffers && buffers >= 10,
        format!("{first:?} for {buffers} buffers"),
    );
    if let Some((origin, scale)) = drawn(cx, 0) {
        reveal(d, view, origin.y + px(200. * scale), cx).await;
    }
    d.frames(200, cx).await;
    let bounds_of = |cx: &mut AsyncApp, place: usize| {
        let size = frame_at(view, place, cx).map(|f| (f.width, f.height))?;
        let (origin, scale) = drawn(cx, place)?;
        Some(Bounds::new(origin, gpui_kit::size(px(size.0 * scale), px(size.1 * scale))))
    };
    let shows = |d: &Driver, cx: &mut AsyncApp, place: usize| {
        let bounds = bounds_of(cx, place)?;
        let (image, scale) = window_picture(d, cx)?;
        Some(region(&image, scale, bounds))
    };
    let painted = shows(d, cx, 0);
    d.ok(
        "3d: the scene is painted in the window: many colours, the blue box among them (not a blank rectangle)",
        painted.is_some_and(|(colours, blue, _)| colours > 40 && blue > 20),
        format!("{painted:?}"),
    );
    d.shot("explainer-3d", None, cx).await;

    // ----- an orbit: a real drag through the window, each move timed (script, render, paint)
    // (A label of f.label3d is a group: its backing, then its words, which are where the label is.)
    let labels = |cx: &mut AsyncApp| {
        frame_at(view, 0, cx)
            .map(|f| {
                f.shapes
                    .iter()
                    .filter(|s| s["k"] != json!("scene3d"))
                    .map(|s| {
                        let words =
                            s["children"].as_array().and_then(|c| c.iter().find(|c| c["k"] == json!("text") || c["k"] == json!("label")));
                        let at = words.unwrap_or(s);
                        let moved = s["matrix"].as_array().map_or((0., 0.), |m| (m[4].as_f64().unwrap_or(0.), m[5].as_f64().unwrap_or(0.)));
                        (
                            s["k"].as_str().unwrap_or("").to_owned(),
                            at["x"].as_f64().or(at["cx"].as_f64()).unwrap_or(0.) + moved.0,
                            at["y"].as_f64().or(at["cy"].as_f64()).unwrap_or(0.) + moved.1,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let (view_before, labels_before, readout_before) = (scene["view"].clone(), labels(cx), readout(cx));
    let Some(centre) = drawing_point(view, 0, 320., 200., cx) else {
        d.ok("3d: the scene's drawing is on the page", false, "");
        return;
    };
    let modifiers = Modifiers::default();
    let before = stats(cx, 0).0;
    let picture_before = shows(d, cx, 0);
    let (moves, renders, together, never_blank) = orbit(d, view, 0, centre, (120., 40.), 30, cx).await;
    let during = stats(cx, 0);
    let settled = d.until(2000, cx, |cx| stats(cx, 0).1 == Some((true, true, 1))).await;
    d.frames(120, cx).await;
    let after = stats(cx, 0).0;
    let (median, worst) = (moves[moves.len() / 2], moves[moves.len() - 1]);
    log::info!(
        "learn: 3d: an orbit's move, handled, rendered and painted: median {median:.1} ms, worst {worst:.1} ms of {}; the scene's picture alone: median {:.1} ms, worst {:.1} ms; at rest {:.1} ms",
        moves.len(),
        renders[renders.len() / 2],
        renders[renders.len() - 1],
        after.rest_ms
    );
    let scene_after = scene_of(cx, 0);
    let (labels_after, picture_after) = (labels(cx), shows(d, cx, 0));
    let released = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.live.drag.borrow().is_none()));
    d.ok(
        "3d: a drag across the scene (a real drag) turns it: a new view each move, and the handle let go",
        scene_after.as_ref().is_some_and(|s| s["view"] != view_before)
            && after.interactive >= before.interactive + 20
            && moves.len() >= 20
            && released,
        format!("{} pictures while turning, released {released}", after.interactive - before.interactive),
    );
    d.ok(
        "3d: the picture in the window differs after the turn",
        matches!((picture_before, picture_after), (Some(a), Some(b)) if a.2 != b.2 && b.0 > 40),
        format!("{picture_before:?} → {picture_after:?}"),
    );
    d.ok(
        "3d: the labels and the pinned dot moved with the scene (f.label3d, f.project)",
        labels_before.len() == 3
            && labels_after.len() == 3
            && labels_before.iter().zip(&labels_after).all(|(a, b)| a.0 == b.0 && ((a.1 - b.1).abs() > 2. || (a.2 - b.2).abs() > 2.)),
        format!("{labels_before:?} → {labels_after:?}"),
    );
    // A machine busy enough to make this small scene slow sends a picture off the UI thread: the last ready frame is shown then.
    d.ok(
        "3d: while turning, the picture shown is always the newest frame's (made where it's painted: the scene and the 2D shapes over it are of one frame)",
        never_blank && (together || during.0.interactive_off_thread > before.interactive_off_thread),
        format!("together {together}, never blank {never_blank}, off thread {}", during.0.interactive_off_thread - before.interactive_off_thread),
    );
    d.ok(
        "3d: turning fetches no geometry again (a frame carries matrices; buffers are fetched once)",
        after.fetched == before.fetched && after.prepared == before.prepared,
        format!("fetched {} → {}, prepared {} → {}", before.fetched, after.fetched, before.prepared, after.prepared),
    );
    d.ok(
        "3d: once the turn ends the scene is drawn once more, at rest",
        settled.is_some_and(|t| t < std::time::Duration::from_millis(600)) && after.rest == before.rest + 1,
        format!("settled in {settled:?}; pictures at rest {} → {}", before.rest, after.rest),
    );
    d.ok(
        "3d: an orbit's move is handled, rendered and painted within a frame (median at most 8 ms)",
        median <= 8.,
        format!("median {median:.1} ms, worst {worst:.1} ms"),
    );
    d.ok("3d: a drag isn't a click", readout(cx).contains("clicks 0") && readout_before.contains("clicks 0"), readout(cx));
    d.shot("explainer-3d-turned", None, cx).await;

    // ----- the scene is a shape: a click and a hover reach the page's handlers
    click_at(d, centre, 1, false, cx).await;
    let clicked = readout(cx);
    mouse(
        d,
        PlatformInput::MouseMove(MouseMoveEvent { position: point(centre.x + px(6.), centre.y), pressed_button: None, modifiers }),
        cx,
    );
    d.frames(60, cx).await;
    let over = readout(cx);
    let same_picture = stats(cx, 0);
    d.ok(
        "3d: a press and release on the scene is a click, and a move over it a hover; neither draws the scene again",
        clicked.contains("clicks 1")
            && over.contains("over yes")
            && same_picture.0.interactive == after.interactive
            && same_picture.0.rest == after.rest
            && same_picture.1 == Some((true, true, 1)),
        format!("{clicked:?} → {over:?}; {same_picture:?}"),
    );

    // ----- zooming: a pinch and a ⌘-wheel are the scene's; a plain wheel is the page's
    let scrolled = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer_scroll_for_test()).map(|s| s.0);
    let (d0, s0) = (distance(cx), scrolled(cx));
    for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Moved, TouchPhase::Ended] {
        mouse(
            d,
            PlatformInput::Pinch(PinchEvent {
                position: centre,
                delta: if phase == TouchPhase::Moved { 0.1 } else { 0. },
                modifiers,
                phase,
            }),
            cx,
        );
        d.frames(20, cx).await;
    }
    let (d1, s1) = (distance(cx), scrolled(cx));
    // Two pinches of a tenth: the scene 1.21 times its size, the camera that much nearer.
    d.ok(
        "3d: a pinch zooms the scene as far as the fingers moved (the camera nearer), and the page stays",
        matches!((d0, d1), (Some(a), Some(b)) if (b - a / 1.21).abs() < 0.02) && s0 == s1,
        format!("distance {d0:?} → {d1:?}, scrolled {s0:?} → {s1:?}"),
    );
    let command = Modifiers { platform: true, ..Modifiers::default() };
    mouse(
        d,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: centre,
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            modifiers: command,
            touch_phase: TouchPhase::Moved,
        }),
        cx,
    );
    d.frames(60, cx).await;
    let (d2, s2) = (distance(cx), scrolled(cx));
    d.ok(
        "3d: a ⌘-wheel zooms it (a notch is 5%, as OrbitControls), and the page stays",
        matches!((d1, d2), (Some(a), Some(b)) if (b - a / 0.95).abs() < 0.02) && s1 == s2,
        format!("distance {d1:?} → {d2:?}, scrolled {s1:?} → {s2:?}"),
    );
    mouse(
        d,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: centre,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            modifiers,
            touch_phase: TouchPhase::Moved,
        }),
        cx,
    );
    d.frames(120, cx).await;
    let (d3, s3) = (distance(cx), scrolled(cx));
    d.ok(
        "3d: a plain wheel over the scene scrolls the page, and the camera stays",
        d3 == d2 && s3 != s2,
        format!("distance {d2:?} → {d3:?}, scrolled {s2:?} → {s3:?}"),
    );
    if let Some(s) = s2 {
        with(d, view, cx, |p, _, cx| p.scroll_explainer_for_test(s, cx));
        d.frames(120, cx).await;
    }

    // ----- a heavier scene's path: its pictures made off the UI thread, the last ready frame shown meanwhile
    with(d, view, cx, |p, _, _| p.explainer_scenes_off_thread_for_test(true));
    let before = stats(cx, 0).0;
    let centre = drawing_point(view, 0, 320., 200., cx).unwrap_or(centre);
    let (painted, _, _, never_blank) = orbit(d, view, 0, centre, (-90., 20.), 24, cx).await;
    let caught_up = d.until(3000, cx, |cx| stats(cx, 0).1 == Some((true, true, 1))).await.is_some();
    let after = stats(cx, 0).0;
    with(d, view, cx, |p, _, _| p.explainer_scenes_off_thread_for_test(false));
    d.ok(
        "3d: drawn off the UI thread, the scene is never blank while turning (the last ready frame stays), frames that come meanwhile are skipped, and it ends on the newest, at rest",
        never_blank && caught_up && after.interactive_off_thread > before.interactive_off_thread && after.interactive - before.interactive <= 25 && after.fetched == before.fetched,
        format!("never blank {never_blank}, caught up {caught_up}, {} pictures off the UI thread for 24 moves; {} moves painted; {before:?} → {after:?}", after.interactive_off_thread - before.interactive_off_thread, painted.len()),
    );

    // ----- a theme change: the scenes are coloured again, a figure with no draw function too
    let colours = |cx: &mut AsyncApp, place: usize| {
        scene_of(cx, place)
            .map(|s| s["objects"].as_array().into_iter().flatten().map(|o| o["color"].to_string()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    if let Some((origin, scale)) = drawn(cx, 1) {
        reveal(d, view, origin.y + px(200. * scale), cx).await;
    }
    d.frames(200, cx).await;
    let (floor_before, box_before, picture_before, rests_before) = (colours(cx, 0), colours(cx, 1), shows(d, cx, 1), stats(cx, 1).0.rest);
    let original = cx.update(|cx| ui::theme(cx).clone());
    let mut other = original.clone();
    other.name = "Check".into();
    std::mem::swap(&mut other.colors.background, &mut other.colors.foreground);
    cx.update(|cx| ui::set_theme(other, cx));
    d.frames(500, cx).await;
    let (floor_after, box_after, picture_after, rests_after) = (colours(cx, 0), colours(cx, 1), shows(d, cx, 1), stats(cx, 1).0.rest);
    d.shot("explainer-3d-theme", None, cx).await;
    cx.update(|cx| ui::set_theme(original, cx));
    d.frames(500, cx).await;
    let (floor_back, box_back) = (colours(cx, 0), colours(cx, 1));
    d.ok(
        "3d: a theme change colours the scenes again (the floor in a neutral; the surface's box of axes, in a figure with no draw function), their pictures made again, and back",
        !floor_before.is_empty() && floor_after != floor_before && floor_back == floor_before && box_after != box_before && box_back == box_before && rests_after > rests_before && matches!((picture_before, picture_after), (Some(a), Some(b)) if a.2 != b.2),
        format!("floor {} → {}; pictures at rest {rests_before} → {rests_after}", floor_before.first().cloned().unwrap_or_default(), floor_after.first().cloned().unwrap_or_default()),
    );
    // The static figure still turns after it.
    let surface_view = scene_of(cx, 1).map(|s| s["view"].clone());
    if let Some(from) = drawing_point(view, 1, 320., 200., cx) {
        drag(d, from, point(from.x + px(70.), from.y + px(20.)), 8, cx).await;
    }
    d.ok(
        "3d: a figure with no draw function turns under a drag (its placed scene follows its camera)",
        scene_of(cx, 1).map(|s| s["view"].clone()) != surface_view && surface_view.is_some(),
        "",
    );
    d.shot("explainer-3d-surface", None, cx).await;

    // ----- agents' view: the scene in the picture, described, and turned by a drag
    let look_at = tool_call(vault, "explainer_figure", json!({ "file": path, "figure": "#fig-scene", "fresh": true }), cx).await;
    let picture = tool_image(&look_at);
    if let Some(p) = &picture {
        let _ = p.save(d.dir.join("agent-figure-3d.png"));
    }
    let whole = |p: &image::RgbaImage| {
        region(p, 1., Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(p.width() as f32), px(p.height() as f32))))
    };
    log::info!("learn: 3d: agent figure:\n{}", look_at.text);
    d.ok(
        "3d: explainer_figure's picture has the scene in it (drawn at rest before the picture; not a blank rectangle), and its report the camera and objects",
        look_at.success
            && picture.as_ref().is_some_and(|p| {
                let (colours, blue, _) = whole(p);
                colours > 40 && blue > 5
            })
            && look_at.text.contains("3D scene")
            && look_at.text.contains("camera at (4, 3, 5) looking at (0, 0.5, 0)")
            && look_at.text.contains("6 objects")
            && look_at.text.contains("drag handles"),
        format!("{} {:?}", look_at.text, picture.as_ref().map(whole)),
    );
    let turned = tool_call(
        vault,
        "explainer_figure",
        json!({ "file": path, "figure": "#fig-scene", "action": "drag", "handle": 0, "from": [320, 200], "to": [420, 230] }),
        cx,
    )
    .await;
    let turned_picture = tool_image(&turned);
    if let Some(p) = &turned_picture {
        let _ = p.save(d.dir.join("agent-figure-3d-turned.png"));
    }
    let camera = |text: &str| text.lines().find(|l| l.contains("3D scene")).map(str::to_owned);
    d.ok(
        "3d: explainer_figure's drag across the scene turns it: the camera's place and the picture change, the scene still in it",
        turned.success
            && camera(&turned.text).is_some()
            && camera(&turned.text) != camera(&look_at.text)
            && matches!((&picture, &turned_picture), (Some(a), Some(b)) if whole(a).2 != whole(b).2 && whole(b).1 > 5),
        format!("{:?} → {:?}", camera(&look_at.text), camera(&turned.text)),
    );
    let preview =
        crate::learn::explainer::agent::preview_visual(&vault.join(&path).to_string_lossy(), 700., 16., &[0., 0.5, 1.], &[], false, cx)
            .await;
    let preview_picture = preview.as_ref().ok().and_then(|p| image::load_from_memory(&p.png).ok()).map(|i| i.to_rgba8());
    if let Some(p) = &preview_picture {
        let _ = p.save(d.dir.join("agent-preview-3d.png"));
    }
    d.ok(
        "3d: html_preview's picture has the scenes in it (each drawn at rest where it is painted)",
        preview_picture.as_ref().is_some_and(|p| {
            let (colours, blue, _) = whole(p);
            colours > 60 && blue > 5
        }) && preview.as_ref().is_ok_and(|p| p.problems.is_empty()),
        format!(
            "{:?} {:?}",
            preview_picture.as_ref().map(whole),
            preview.as_ref().map(|p| (&p.figures, &p.problems)).map_err(String::clone)
        ),
    );
    // Its film strips: the 3D sampler's three scenes, each from two more angles.
    let strips: Vec<image::RgbaImage> = preview
        .as_ref()
        .map(|p| p.strips.iter().filter_map(|(_, png)| image::load_from_memory(png).ok()).map(|i| i.to_rgba8()).collect())
        .unwrap_or_default();
    for (k, strip) in strips.iter().enumerate() {
        let _ = strip.save(d.dir.join(format!("agent-preview-3d-strip{}.png", k + 1)));
    }
    d.ok(
        "3d: html_preview's `frames` pictures each scene from two more angles (a strip a scene, its tiles differing)",
        strips.len() == 3
            && strips.iter().all(|s| {
                let w = s.width().saturating_sub(32) / 3;
                let tile = |i: u32| image::imageops::crop_imm(s, 8 + i * (w + 8), 8, w, s.height().saturating_sub(16)).to_image();
                tile(0) != tile(1) && tile(1) != tile(2)
            })
            && preview.as_ref().is_ok_and(|p| p.strips.iter().all(|(what, _)| what.contains("turned 72°"))),
        format!("{:?}", preview.as_ref().map(|p| p.strips.iter().map(|(what, _)| what.clone()).collect::<Vec<_>>()).map_err(String::clone)),
    );
    pictures(vault, &path, "3d", &[], cx).await;

    // ----- buffers that go: a geometry made again on every draw doesn't pile up in the renderer
    let changing = r##"<!doctype html>
<meta charset="utf-8">
<title>Changing</title>
<script src="explainer.js"></script>
<figure><script>
figure({ width: 320, height: 200 }, f => {
  const { THREE, scene, camera } = f.three({ position: [3, 2, 4] });
  const size = f.slider('size', { min: 0.5, max: 2, step: 0.01, value: 1 });
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'cyan' }));
  scene.add(mesh);
  return () => { mesh.geometry = new THREE.BoxGeometry(size.value, 1, 1); f.render(scene, camera); };
});
</script></figure>
"##;
    let _ = std::fs::write(content.join("Changing.html"), changing);
    let path = format!("{folder}/Changing.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(200, cx).await;
    let slider = frame_at(view, 0, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Slider { id, .. } = c { Some(id.clone()) } else { None }));
    for i in 0..40 {
        if let Some(id) = &slider {
            with(d, view, cx, |p, _, cx| p.explainer_event(0, json!({ "k": "input", "control": id, "value": 0.5 + i as f32 * 0.03 }), cx));
        }
        d.frames(20, cx).await;
    }
    d.frames(300, cx).await;
    let (made, shown) = stats(cx, 0);
    d.ok(
        "3d: a geometry that changes is fetched as it changes, and those no recent frame names are let go",
        loaded && slider.is_some() && made.fetched >= 40 && made.prepared <= 8 && shown == Some((true, true, 1)),
        format!("{made:?} {shown:?}"),
    );
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(60, cx).await;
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
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0)))
        .await
        .is_some();
    d.frames(300, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "the sampler page draws in the format (no problems), its figures mounted",
        loaded && report.as_ref().is_some_and(|r| r.mounted == r.programs && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    // `f.every` from setup ticks three times by itself, then stops.
    let readout = |cx: &mut AsyncApp, place: usize| frame_at(view, place, cx).and_then(|f| f.readout).unwrap_or_default();
    let ticked = d.until(3000, cx, |cx| readout(cx, 0).contains("ticks 3")).await.is_some();
    let idle = look(view, cx, |p, _| p.explainer_timing_for_test(0)).is_some_and(|t| !t.pending);
    d.ok("a timer started in setup (f.every) ticks the figure until it clears itself", ticked && idle, readout(cx, 0));
    // Play: animated every display frame, then Replay.
    let play = frame_at(view, 0, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Play { id, .. } = c { Some(id.clone()) } else { None }))
        .unwrap_or_default();
    let frames_before = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let pressed = control_bounds(d, view, &format!("explainer-f0-{play}-p"), cx).await;
    if let Some(b) = pressed {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let animating = look(view, cx, |p, _| p.explainer_timing_for_test(0)).is_some_and(|t| t.animating);
    let done = d.until(3000, cx, |cx| readout(cx, 0).contains("played all")).await.is_some();
    d.frames(100, cx).await;
    let frames_after = look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let label = frame_at(view, 0, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Play { label, .. } = c { Some(label.clone()) } else { None }))
        .unwrap_or_default();
    let (last, longest) = look(view, cx, |p, _| p.explainer.as_ref().map_or((0., 0.), |e| e.live.render_ms.get()));
    log::info!(
        "learn: the sampler page builds in {last:.1} ms (longest {longest:.1} ms); Play gave {} frames",
        frames_after - frames_before
    );
    d.ok(
        "Play (a real click) animates its figure every frame to the end, then offers Replay",
        pressed.is_some() && animating && done && frames_after > frames_before + 5 && label.contains("Replay"),
        format!("animating {animating}, {} frames, label {label:?}, readout {:?}", frames_after - frames_before, readout(cx, 0)),
    );
    // The readout faded in when it changed.
    let fading = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.live.readout_at.borrow().contains_key(&0)));
    d.ok("a changed readout fades in (its fade started)", fading, "");
    // A toggle and a text field.
    let toggle = frame_at(view, 0, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Toggle { id, .. } = c { Some(id.clone()) } else { None }))
        .unwrap_or_default();
    with(d, view, cx, |p, _, cx| p.explainer_event(0, json!({ "k": "input", "control": toggle, "value": true }), cx));
    d.frames(60, cx).await;
    let field_id = frame_at(view, 0, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Input { id, .. } = c { Some(id.clone()) } else { None }))
        .unwrap_or_default();
    let field = control_bounds(d, view, &format!("explainer-f0-{field_id}-i"), cx).await;
    if let Some(b) = field {
        click_at(d, b.center(), 1, false, cx).await;
        d.type_text("Ada");
        d.frames(100, cx).await;
    }
    d.ok(
        "a toggle and a text field (clicked and typed into for real) redraw the figure",
        field.is_some() && readout(cx, 0).contains("grid on") && readout(cx, 0).contains("name Ada"),
        format!("{} (field at {field:?})", readout(cx, 0)),
    );
    d.shot("explainer-sampler", None, cx).await;

    // Checklists: ticking one redraws the figure that reads it, and is kept.
    d.ok("a figure reads the checklist's ticks (f.checked)", readout(cx, 1) == "ticked 0 of 2", readout(cx, 1));
    let tick = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().get("tick").copied()));
    let _ = tick;
    with(d, view, cx, |p, _, cx| p.toggle_explainer_tick("spec-a", 1, cx));
    d.frames(60, cx).await;
    let kept = crate::learn::explainer::store::load(vault, &path);
    d.ok(
        "ticking a checklist item redraws the figure reading it and keeps the tick (support folder)",
        readout(cx, 1) == "ticked 1 of 2" && kept.get("checklist:spec-a") == Some(&json!([1])),
        format!("{:?} {kept:?}", readout(cx, 1)),
    );
    // Stopwatch: Start, a lap, Stop; kept.
    with(d, view, cx, |p, _, cx| p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Start, cx));
    d.frames(1200, cx).await;
    with(d, view, cx, |p, _, cx| {
        p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Lap("Part A".into()), cx)
    });
    with(d, view, cx, |p, _, cx| p.explainer_stopwatch("stop-watch:0", crate::learn::explainer::components::Watch::Stop, cx));
    d.frames(60, cx).await;
    let watch =
        look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.stopwatches.borrow().get("stop-watch:0").cloned())).unwrap_or_default();
    let kept = crate::learn::explainer::store::load(vault, &path).get("stop-watch:0").cloned();
    d.ok(
        "the stopwatch runs, takes a lap and stops, kept across runs",
        watch.end.is_some_and(|e| e >= 1000.) && watch.laps.contains_key("Part A") && kept.is_some(),
        format!("{watch:?} {kept:?}"),
    );

    // Reopened: the tick and the stopwatch are as they were left.
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(60, cx).await;
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    d.until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0))).await;
    d.frames(200, cx).await;
    let ticks = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.ticks.borrow().get("spec-a").cloned()));
    let watch_again = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.stopwatches.borrow().get("stop-watch:0").cloned()));
    d.ok(
        "reopened, the explainer keeps its ticks (and the figure reads them) and its stopwatch",
        ticks == Some(vec![false, true]) && readout(cx, 1) == "ticked 1 of 2" && watch_again.as_ref() == Some(&watch),
        format!("{ticks:?} {:?} {watch_again:?}", readout(cx, 1)),
    );

    // Copy and download.
    with(d, view, cx, |p, _, cx| p.explainer_link(&crate::learn::explainer::page::LinkAction::Copy { target: "src".into() }, cx));
    d.frames(30, cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|i| i.text());
    let wanted = "def f(x):\n    return x * 2";
    let link_says = look(view, cx, |p, _| p.explainer_copied("link:src"));
    d.ok(
        "a copy link copies its listing's text, and reads Copied",
        copied.as_deref() == Some(wanted) && link_says,
        format!("{copied:?} {link_says}"),
    );
    with(d, view, cx, |p, _, cx| {
        p.explainer_link(&crate::learn::explainer::page::LinkAction::Download { file: "f.py".into(), target: "src".into() }, cx)
    });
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
    let copy_button = look(view, cx, |p, _| {
        p.explainer.as_ref().and_then(|e| e.live.bounds.borrow().iter().find(|(k, _)| k.starts_with("explainer-copy-")).map(|(_, b)| *b))
    });
    if let Some((_, _, _, b)) = &code {
        mouse(
            d,
            PlatformInput::MouseMove(MouseMoveEvent { position: b.center(), pressed_button: None, modifiers: Modifiers::default() }),
            cx,
        );
        d.frames(60, cx).await;
    }
    d.shot("explainer-copy-hover", None, cx).await;
    let copy_button = copy_button.or_else(|| {
        look(view, cx, |p, _| {
            p.explainer
                .as_ref()
                .and_then(|e| e.live.bounds.borrow().iter().find(|(k, _)| k.starts_with("explainer-copy-")).map(|(_, b)| *b))
        })
    });
    if let Some(b) = copy_button {
        click_at(d, b.center(), 1, false, cx).await;
    }
    let copied = crate::app_clipboard::test_copied().last().and_then(|i| i.text());
    d.ok(
        "a listing's Copy button (a real click) copies its text",
        copy_button.is_some() && copied.as_deref() == Some(wanted),
        format!("{copied:?} at {copy_button:?}"),
    );

    // Term links: hovering shows the definition, or that it isn't defined.
    let units = look(view, cx, |p, _| p.explainer_units_for_test());
    let prose = units.iter().find(|u| u.1.starts_with("The upstream gradient")).cloned();
    let mut cards = (None, None);
    if let Some((index, text, _, b)) = &prose {
        reveal(d, view, b.origin.y, cx).await;
        for (word, slot) in [("upstream", 0), ("tensor", 1)] {
            let at = text.find(word).unwrap_or(0) + 2;
            if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, at)) {
                mouse(
                    d,
                    PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }),
                    cx,
                );
                d.frames(80, cx).await;
                let hovered = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().as_ref().map(|h| h.0.clone())));
                let found = hovered
                    .as_ref()
                    .and_then(|t| look(view, cx, |p, _| p.explainer_terms().and_then(|terms| terms.find(t).map(|e| e.1.clone()))));
                if slot == 0 {
                    d.shot("explainer-term", None, cx).await;
                    cards.0 = Some((hovered, found));
                } else {
                    cards.1 = Some((hovered, found));
                }
            }
        }
        mouse(
            d,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(5.), px(5.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        d.frames(60, cx).await;
    }
    let gone = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.term_hover.borrow().is_none()));
    d.ok(
        "hovering a term link shows its definition from Terminology.md; one not there says so; moving off hides it",
        matches!(&cards.0, Some((Some(t), Some(def))) if t == "upstream gradient" && def.contains("out.grad"))
            && matches!(&cards.1, Some((Some(t), None)) if t == "tensor")
            && gone,
        format!("{cards:?}, gone {gone}"),
    );
    // The page scrolled under a resting pointer: the card leaves with its link (or moves to the one now under the pointer).
    if let Some((index, text, _, _)) = &prose {
        let at = text.find("upstream").unwrap_or(0) + 2;
        if let Some(p) = look(view, cx, |p, _| p.explainer_point_for_test(*index, at)) {
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }), cx);
            d.frames(80, cx).await;
            let before = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().clone()));
            mouse(
                d,
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: p,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }),
                cx,
            );
            d.frames(80, cx).await;
            let after = look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.term_hover.borrow().clone()));
            let follows = after.as_ref().is_none_or(|(_, b)| b.contains(&p));
            d.ok("scrolling the page under a still pointer takes a term's card with its link: it goes, or shows for the link now under the pointer", before.is_some() && follows, format!("{before:?} → {after:?} at {p:?}"));
        }
        mouse(
            d,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(5.), px(5.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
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
        d.ok(
            "a double click selects a word of the prose",
            word.as_ref().is_some_and(|s| s.text == "flows" && s.start.section.as_ref().is_some_and(|(n, t)| *n == 1 && t == "Controls")),
            format!("{word:?}"),
        );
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
        let ok = across.as_ref().is_some_and(|s| {
            s.text.starts_with("formula.")
                && s.text.contains("Play, a toggle")
                && s.text.ends_with("def f(x):")
                && s.start.kind == "paragraph"
                && s.end.kind == "code"
        });
        d.ok(
            "a drag selects across paragraphs, a caption, a checklist and into a code listing; ⌘C copies it as plain text",
            ok && copied == across.as_ref().map(|s| s.text.clone()),
            format!("{across:?} copied {copied:?} from {from:?} to {to:?}"),
        );
        // Math copies as its TeX; shift-click extends.
        let start = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find("Then").unwrap_or(0)));
        let end = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find(" is a").unwrap_or(0)));
        if let (Some(start), Some(end)) = (start, end) {
            click_at(d, start, 1, false, cx).await;
            click_at(d, end, 1, true, cx).await;
        }
        let math = look(view, cx, |p, _| p.explainer_selection());
        d.ok(
            "shift-click extends the selection; a formula copies as its TeX in $…$",
            math.as_ref().is_some_and(|s| s.text == "Then $x^2$"),
            format!("{math:?}"),
        );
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
        d.ok(
            "a table's cells select as rows of tab-separated cells",
            table.as_ref().is_some_and(|s| s.text == "Name\tValue\na\t1"),
            format!("{table:?}"),
        );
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
        let in_text = found.as_ref().is_some_and(|(m, _)| {
            m.iter().all(|(u, a, b)| units.iter().find(|x| x.0 == *u).is_some_and(|x| x.1[*a..*b].eq_ignore_ascii_case("the")))
        });
        d.ok(
            "⌘F opens Find; every match of the query (any case) is found in the page's text; Enter steps to the next",
            opened && all > 1 && in_text && found.as_ref().and_then(|f| f.1) == Some(0) && stepped == Some(1),
            format!("opened {opened}, {all} matches, stepped to {stepped:?}"),
        );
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
            mouse(
                d,
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: from,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            d.frames(10, cx).await;
            let below = point(from.x, bounds.bottom() + px(30.));
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: below, pressed_button: Some(MouseButton::Left), modifiers }), cx);
            d.frames(90, cx).await;
            let scrolled = look(view, cx, |p, _| p.explainer.as_ref().map_or(px(0.), |e| -e.scroll.offset().y));
            mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: below, modifiers, click_count: 1 }), cx);
            d.frames(30, cx).await;
            let selected = look(view, cx, |p, _| p.explainer_selection());
            let stopped = look(view, cx, |p, _| p.explainer.as_ref().is_some_and(|e| e.autoscroll.is_none()));
            d.ok(
                "dragging a selection past the page's bottom edge scrolls the page, the selection following; letting go stops it",
                max > px(0.) && scrolled > px(60.) && selected.as_ref().is_some_and(|s| s.text.len() > text.len()) && stopped,
                format!(
                    "scrolled {scrolled:?} of {max:?}, {} chars selected, stopped {stopped}",
                    selected.as_ref().map_or(0, |s| s.text.len())
                ),
            );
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
        d.ok(
            &format!("{file}: ticking its checklists ({ticks} ticks) redraws the figures that read them, without an error"),
            frames.iter().flatten().all(|f| f.error.is_none()),
            format!("{ticks} ticks"),
        );
    }
    log::info!("learn: {file}: {driven} interactive figures driven, {actions} actions");
    d.ok(
        &format!("{file}: every interactive figure driven (steppers, choices, buttons, sliders, drags, timers) without an error"),
        stopped.is_empty(),
        format!("{driven} figures, {actions} actions, stopped: {stopped:?}"),
    );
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
    let paragraph = |n: usize| {
        format!(
            "<p>{}</p>",
            (0..90)
                .map(|i| ["the", "gradient", "flows", "back", "through", "each", "node", "of", "graph"][(i + n) % 9])
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let mut html = String::from(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Reading page</title>\n<script src=\"explainer.js\"></script>\n<header><h1>Reading page</h1><p class=\"byline\">A long page for the reader's checks.</p></header>\n",
    );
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
    mouse(
        d,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        }),
        cx,
    );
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
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 > 0)))
        .await
        .is_some();
    d.frames(200, cx).await;
    let (outline_open, settings_open, _) = look(view, cx, |p, _| p.reading_chrome_for_test());
    d.ok(
        "an explainer opens with its outline and settings hidden",
        loaded && !outline_open && !settings_open,
        format!("loaded {loaded}, outline {outline_open}, settings {settings_open}"),
    );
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
    d.ok(
        "at the top the foot reads 0% and the whole page's time",
        at_top.as_ref().is_some_and(|p| p.fraction == 0. && p.seconds_left > 60.),
        format!("{at_top:?}"),
    );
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
        middle.as_ref().is_some_and(|p| {
            p.fraction > 0.2 && p.fraction < 0.9 && p.seconds_left < total - 30. && p.current.is_some() && p.current == expected_current
        }),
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
    d.ok(
        "in a narrow pane the outline floats over the page and closes once a heading is chosen",
        !narrow || !look(view, cx, |p, _| p.reading_chrome_for_test().0),
        narrow,
    );
    d.ok(
        "a click on an outline entry scrolls to its heading, and it becomes the current one",
        target.is_some_and(|t| (t - scrolled).abs() < 2.) && current.is_some_and(|c| c >= 6),
        format!("scrolled {scrolled}, heading at {target:?}, current {current:?}"),
    );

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
            layer
                .units
                .iter()
                .find(|(_, u)| u.bounds.bottom() > top + px(1.))
                .map(|(i, u)| (*i, f32::from((top - u.bounds.top()) / u.bounds.size.height)))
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
        ReadingSettings {
            size: 21.,
            line: LineSpacing::Loose,
            width: crate::learn::explainer::reading::Width::Narrow,
            ..ReadingSettings::default()
        },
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
        let button = look(view, cx, |p, _| {
            p.explainer.as_ref().map(|e| if at == 0 { e.reader.settings_button_at.get() } else { e.reader.outline_button_at.get() })
        });
        let open =
            |cx: &mut AsyncApp| look(view, cx, |p, _| if at == 0 { p.reading_chrome_for_test().1 } else { p.reading_chrome_for_test().0 });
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
    d.ok(
        "the reading settings and outline buttons toggle: a second real click closes what the first opened",
        toggles.iter().all(|(_, t)| *t == Some((true, false))),
        format!("{toggles:?}"),
    );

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
    let same =
        |a: Option<(usize, f32)>, b: Option<(usize, f32)>| matches!((a, b), (Some((i, x)), Some((j, y))) if i == j && (x - y).abs() < 0.05);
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
        let call = crate::app_tools::Call {
            name: name.into(),
            args: crate::app_tools::Args::from_value(&args),
            vault: vault.to_owned(),
            chat: None,
        };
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
            top.success
                && picture.as_ref().is_some_and(|p| {
                    (p.width() as f32 - crate::learn::explainer::agent::WIDTH).abs() < 2. && p.height() > 900 && colours(p) > 20
                }),
            format!("{} {:?} colours {:?}", top.text, picture.as_ref().map(|p| (p.width(), p.height())), picture.as_ref().map(colours)),
        );
        let stopped: Vec<&str> = top.text.lines().filter(|l| l.contains("stopped with an error") || l.contains("program failed")).collect();
        let expected = match broken {
            Some(id) => stopped.len() == 1 && stopped[0].contains(id) && stopped[0].contains("broken on purpose"),
            None => stopped.is_empty(),
        };
        d.ok(
            &format!("{file}: view_explainer lists the outline, and only the figures that stopped"),
            top.text.contains("Outline") && top.text.contains("(in view)") && expected,
            &top.text,
        );
        let end = call(vault, "view_explainer", json!({ "file": file, "lesson": lesson, "at": "bottom" }), cx).await;
        if let Some(p) = image(&end) {
            let _ = p.save(d.dir.join(format!("agent-view-{}-end.png", i + 1)));
        }
        d.ok(
            &format!("{file}: view_explainer at the bottom is at the page's end"),
            end.success && (end.text.contains("(the end)") || end.text.contains("(the whole page)")),
            &end.text,
        );
        // A stepper stepped, and a handle dragged, on the first figures that have them.
        let figure_of = |text: &str, what: &str| -> Option<String> {
            text.lines().filter(|l| l.starts_with("- Figure") || l.starts_with("- #")).find(|l| l.contains(what)).and_then(|l| {
                let name = l.trim_start_matches("- ").split(':').next()?.split(" (").next()?.to_owned();
                Some(name)
            })
        };
        if !stepped && let Some(figure) = figure_of(&top.text, "stepper `") {
            let look =
                call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "fresh": true }), cx).await;
            let next =
                call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "action": "next" }), cx).await;
            if let Some(p) = image(&next) {
                let _ = p.save(d.dir.join(format!("agent-figure-{}-next.png", i + 1)));
            }
            log::info!("learn: agent figure {figure} of {file}:\n{}\n---\n{}", look.text, next.text);
            let step = |t: &str| t.lines().find(|l| l.contains("stepper `")).map(str::to_owned);
            d.ok(
                &format!("{file}: explainer_figure steps {figure} forward, with a picture of it"),
                look.success
                    && next.success
                    && step(&look.text) != step(&next.text)
                    && step(&next.text).is_some_and(|s| s.contains(" 2 of "))
                    && image(&next).is_some_and(|p| colours(&p) > 10),
                format!("{:?} → {:?}", step(&look.text), step(&next.text)),
            );
            stepped = true;
        }
        if !dragged && let Some(figure) = figure_of(&top.text, "drag handle") {
            let look =
                call(vault, "explainer_figure", json!({ "file": file, "lesson": lesson, "figure": figure, "fresh": true }), cx).await;
            let at = look.text.lines().find(|l| l.contains("drag handles")).and_then(|l| {
                let s = l.split(" at (").nth(1)?;
                let (x, rest) = s.split_once(", ")?;
                let y = rest.split(')').next()?;
                Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))
            });
            let (x, y) = at.unwrap_or((100., 100.));
            let moved = call(
                vault,
                "explainer_figure",
                json!({ "file": file, "lesson": lesson, "figure": figure, "action": "drag", "handle": 0, "to": [x - 40., y] }),
                cx,
            )
            .await;
            if let Some(p) = image(&moved) {
                let _ = p.save(d.dir.join(format!("agent-figure-{}-drag.png", i + 1)));
            }
            log::info!("learn: agent drag {figure} of {file}:\n{}\n---\n{}", look.text, moved.text);
            let readout = |t: &str| t.lines().find(|l| l.starts_with("- readout") || l.contains("drag handles")).map(str::to_owned);
            d.ok(
                &format!("{file}: explainer_figure drags {figure}'s handle, and the figure changes"),
                look.success
                    && moved.success
                    && (readout(&look.text) != readout(&moved.text)
                        || look.images.first().map(|i| &i.data) != moved.images.first().map(|i| &i.data)),
                format!("{:?} → {:?}", readout(&look.text), readout(&moved.text)),
            );
            dragged = true;
        }
    }
    d.ok(
        "explainer_figure stepped a stepper and dragged a handle in the example's figures",
        stepped && dragged,
        format!("stepped {stepped}, dragged {dragged}"),
    );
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
    d.ok(
        "the agents' view keeps nothing of the learner's (place, ticks, watches)",
        kept_before == kept_after,
        format!("{kept_before:?} → {kept_after:?}"),
    );
}

/// A page for the agents' view in the base run: a stepper, a handle to
/// drag, a figure that stops on purpose, and enough text to scroll.
fn agent_page() -> String {
    let filler: String = (0..6).map(|i| format!("<p>Paragraph {i} of the long section, so the page is taller than the view. The chain rule multiplies a local derivative by the upstream gradient, one node at a time, from the output back to every input.</p>\n")).collect();
    format!(
        r##"<!doctype html>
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
"##
    )
}

/// The agents' view in the base run, on [`agent_page`].
pub async fn agent_view_page(d: &mut Driver, vault: &Path, lesson: &str, cx: &mut AsyncApp) {
    let content = vault.join("Learning").join(lesson).join("Content");
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Agent view.html"), agent_page());
    agent_view(d, vault, lesson, &["Agent view.html".to_owned()], Some("fig-broken"), cx).await;
}

/// A figure program's place among the page's (`Doc::figures`) and its
/// figure's index (its card's key), by its id.
pub(super) fn place_of(view: &Entity<LearnPane>, id: &str, cx: &mut AsyncApp) -> Option<(usize, usize)> {
    look(view, cx, |p, _| {
        p.explainer
            .as_ref()?
            .loaded
            .as_ref()?
            .doc
            .figures
            .iter()
            .enumerate()
            .find(|(_, s)| s.id.as_deref() == Some(id))
            .map(|(place, s)| (place, s.figure))
    })
}

/// Where a figure's card was last drawn (window coordinates), by its index.
pub(super) fn card_of(view: &Entity<LearnPane>, index: usize, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.cards.borrow().get(&index).copied()))
}

/// The check's window at another size, drawn until it settles.
pub(super) async fn resize(d: &Driver, width: f32, height: f32, cx: &mut AsyncApp) {
    d.with_window(cx, |window, _| window.resize(size(px(width), px(height))));
    crate::capture::mac::set_content_size(d.ns(), width as f64, height as f64);
    d.frames(500, cx).await;
}

/// A press and release at `at`, each drawn at once and nothing awaited after
/// (what follows samples the frames of what the click started).
pub(super) fn press(d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
        cx,
    );
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }), cx);
}

/// `NOTOLIBRA_LEARN_PICTURES=<folder>`: every figure of a page as the
/// agents' view pictures it (`explainer_figure`), and the page at `places`
/// (`view_explainer`, each a name, an `at` and a width), saved there to look
/// at. The samplers double as the galleries of their parts.
pub(super) async fn pictures(vault: &Path, path: &str, stem: &str, places: &[(&str, &str, f32)], cx: &mut AsyncApp) {
    let Ok(dir) = std::env::var("NOTOLIBRA_LEARN_PICTURES") else { return };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let ids: Vec<String> = learn::explainer::doc::parse(&std::fs::read_to_string(vault.join(path)).unwrap_or_default())
        .figures
        .iter()
        .filter_map(|f| f.id.clone())
        .collect();
    for (n, id) in ids.iter().enumerate() {
        let result = tool_call(vault, "explainer_figure", json!({ "file": path, "figure": format!("#{id}"), "fresh": n == 0 }), cx).await;
        match tool_image(&result) {
            Some(picture) => {
                let _ = picture.save(dir.join(format!("{stem}-{:02}-{id}.png", n + 1)));
            }
            None => log::warn!("learn: no picture of {path} #{id}: {}", result.text),
        }
        // A figure with a stepper, three steps on: what it shows part-way through.
        if result.text.contains("stepper `") {
            let mut stepped = None;
            for _ in 0..3 {
                stepped = Some(
                    tool_call(vault, "explainer_figure", json!({ "file": path, "figure": format!("#{id}"), "action": "next" }), cx).await,
                );
            }
            if let Some(picture) = stepped.as_ref().and_then(tool_image) {
                let _ = picture.save(dir.join(format!("{stem}-{:02}-{id}-step-4.png", n + 1)));
            }
        }
    }
    for (name, at, width) in places {
        let result = tool_call(vault, "view_explainer", json!({ "file": path, "at": at, "width": width, "fresh": true }), cx).await;
        match tool_image(&result) {
            Some(picture) => {
                let _ = picture.save(dir.join(format!("{stem}-page-{name}.png")));
            }
            None => log::warn!("learn: no picture of {path} at {at}: {}", result.text),
        }
    }
    log::info!("learn: pictures of {path} saved in {}", dir.display());
}

/// A tutor's block of 24 cubes (`CASE_TENSOR_3D_BLOCK`: `fit`, `f.faceText`
/// on every cube, `f.label3d`s) turned through the window: each move is
/// timed, and the camera keeps its distance as the block turns (a camera
/// that frames its scene frames what it holds, not the outline it shows
/// from here). Run with the 3D check.
pub async fn tensor_block(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("A block of cubes.html"), learn::explainer::CASE_TENSOR_3D_BLOCK);
    let _ = learn::explainer::install_runtime(&content);
    d.frames(700, cx).await;
    let path = format!("{folder}/A block of cubes.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(300, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "3d block: the tutor's block of cubes draws with no problems",
        loaded && report.as_ref().is_some_and(|r| r.mounted == 1 && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    let distance = |cx: &mut AsyncApp| {
        let scene = frame_at(view, 0, cx).and_then(|f| f.shapes.iter().find(|s| s["k"] == json!("scene3d")).cloned())?;
        let (p, t) = (scene["camera"]["position"].as_array()?.clone(), scene["camera"]["target"].as_array()?.clone());
        Some((0..3).map(|i| (p[i].as_f64().unwrap_or(0.) - t[i].as_f64().unwrap_or(0.)).powi(2)).sum::<f64>().sqrt())
    };
    let stats = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer_scenes_for_test(0)).unwrap_or_default();
    let _ = d.until(5000, cx, |cx| stats(cx).1 == Some((true, true, 1))).await;
    let Some(centre) = drawing_point(view, 0, 320., 230., cx) else {
        d.ok("3d block: the scene's drawing is on the page", false, "");
        return;
    };
    let (mut moves, mut renders, mut distances, mut steps) = (Vec::new(), Vec::new(), Vec::new(), 0);
    distances.extend(distance(cx));
    // A whole turn and more, in pieces, the distance read between them.
    for _ in 0..8 {
        let (m, r, _, _) = orbit(d, view, 0, centre, (70., 0.), 20, cx).await;
        steps += 20;
        moves.extend(m);
        renders.extend(r);
        d.frames(30, cx).await;
        distances.extend(distance(cx));
        if std::env::var("NOTOLIBRA_LEARN_BLOCK_SHOTS").is_ok() || distances.len() == 3 {
            d.shot(&format!("explainer-3d-block-turned-{}", distances.len() - 1), None, cx).await;
        }
    }
    moves.sort_by(f32::total_cmp);
    renders.sort_by(f32::total_cmp);
    let (median, worst) = (moves.get(moves.len() / 2).copied().unwrap_or(f32::MAX), moves.last().copied().unwrap_or(f32::MAX));
    let render = renders.get(renders.len() / 2).copied().unwrap_or(0.);
    log::info!(
        "learn: 3d block: an orbit's move, handled, rendered and painted: median {median:.1} ms, worst {worst:.1} ms of {} painted for {steps} moves; the scene's picture alone: median {render:.1} ms; distances {distances:?}",
        moves.len()
    );
    let (near, far) = distances.iter().fold((f64::MAX, 0f64), |(a, b), v| (a.min(*v), b.max(*v)));
    d.ok(
        "3d block: the camera keeps its distance as the block turns (within 1%)",
        distances.len() == 9 && far - near <= 0.01 * far,
        format!("{distances:?}"),
    );
    d.ok(
        "3d block: an orbit's move is handled, rendered and painted within a frame (median at most 8 ms), nearly every move painted",
        median <= 8. && moves.len() * 10 >= steps * 9,
        format!("median {median:.1} ms, worst {worst:.1} ms, {} painted of {steps}", moves.len()),
    );
}

/// Format version 4's motion and layout (docs/learn-visuals.md, phase 3):
/// the motion sampler drawn and acted on through the window. A tween runs
/// and stops; a timeline plays, pauses and is scrubbed by a real drag of its
/// track; keyed shapes are mid-way after half their transition and settled
/// after it, drawn once, each frame timed; a view's handler gets the view's
/// coordinates; reduced motion jumps to the end; a wide figure and a grid
/// lay out at a wide and a narrow width; and nothing ticks once it is idle.
/// `NOTOLIBRA_LEARN_ONLY=motion` runs it (and the kits) alone.
pub async fn sampler_motion(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    type Played = Option<(String, String, bool, Option<crate::learn::explainer::engine::Scrub>)>;
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Version 4 in motion.html"), learn::explainer::V4_MOTION_SAMPLER);
    let _ = learn::explainer::install_runtime(&content);
    // The vault's index hears of the new files before the page opens (a change to an open page runs it again).
    d.frames(700, cx).await;
    let path = format!("{folder}/Version 4 in motion.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(400, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "motion: the sampler draws in the format (no problems), every figure mounted",
        loaded
            && report.as_ref().is_some_and(|r| r.programs == 15 && r.mounted == r.programs && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    let programs = report.as_ref().map_or(0, |r| r.programs);
    let timing = |cx: &mut AsyncApp, place: usize| look(view, cx, |p, _| p.explainer_timing_for_test(place)).unwrap_or_default();
    let readout = |cx: &mut AsyncApp, place: usize| frame_at(view, place, cx).and_then(|f| f.readout).unwrap_or_default();
    let frames = |cx: &mut AsyncApp| look(view, cx, |p, _| p.explainer.as_ref().map_or(0, |e| e.live.frames.get()));
    let drawn = |cx: &mut AsyncApp, place: usize| {
        look(view, cx, |p, _| p.explainer.as_ref().and_then(|e| e.live.drawings.borrow().get(&place).copied()))
    };
    let busy = |cx: &mut AsyncApp| (0..programs).filter(|place| timing(cx, *place).pending).collect::<Vec<_>>();
    let play_of = |frame: &Frame| -> Played {
        frame.controls.iter().find_map(|c| {
            if let Control::Play { id, label, playing, scrub, .. } = c { Some((id.clone(), label.clone(), *playing, *scrub)) } else { None }
        })
    };
    let button_of =
        |frame: &Frame| frame.controls.iter().find_map(|c| if let Control::Button { id, .. } = c { Some(id.clone()) } else { None });
    let circles = |frame: &Frame| {
        flat(&frame.shapes)
            .into_iter()
            .filter(|s| s["k"] == json!("circle"))
            .map(|s| (s["cx"].as_f64().unwrap_or(0.) as f32, s["cy"].as_f64().unwrap_or(0.) as f32, s["r"].as_f64().unwrap_or(0.) as f32))
            .collect::<Vec<_>>()
    };
    let at_start = busy(cx);
    d.ok("motion: nothing ticks at rest (a paused timeline, no tween yet)", at_start.is_empty(), format!("pending: {at_start:?}"));

    // ----- a tween: a real click starts it; it runs by the clock and stops
    let (Some((tween, _)), Some((line, _)), Some((sixty, sixty_card)), Some((sorting, _)), Some((entering, _)), Some((viewed, _))) = (
        place_of(view, "fig-tween", cx),
        place_of(view, "fig-timeline", cx),
        place_of(view, "fig-sixty", cx),
        place_of(view, "fig-keyed", cx),
        place_of(view, "fig-enter", cx),
        place_of(view, "fig-view", cx),
    ) else {
        d.ok("motion: the sampler's figures are on the page", false, "");
        return;
    };
    let move_button = frame_at(view, tween, cx).and_then(|f| button_of(&f)).unwrap_or_default();
    let before = frames(cx);
    let moved = control_bounds(d, view, &format!("explainer-f{tween}-{move_button}-b"), cx).await;
    if let Some(b) = moved {
        press(d, b.center(), cx);
    }
    // Its frames timed for a moment, as the keyed transition's are below: what any animating figure's frame costs on this page.
    let (mut plain_costs, mut spent, mut seen, timed) = (Vec::new(), 0f32, frames(cx), std::time::Instant::now());
    while timed.elapsed().as_secs_f32() < 0.5 {
        let started = std::time::Instant::now();
        d.draw();
        spent += started.elapsed().as_secs_f32() * 1000.;
        let arrived = frames(cx);
        if arrived > seen {
            plain_costs.push(spent);
            (spent, seen) = (0., arrived);
        }
        d.wait(4, cx).await;
    }
    plain_costs.sort_by(f32::total_cmp);
    log::info!(
        "learn: motion: a tween's frame (one circle moved; ticked, rendered and painted): median {:.1} ms, worst {:.1} ms of {}",
        plain_costs.get(plain_costs.len() / 2).copied().unwrap_or(0.),
        plain_costs.last().copied().unwrap_or(0.),
        plain_costs.len()
    );
    let running = timing(cx, tween).animating;
    let part_way = frame_at(view, tween, cx).map(|f| circles(&f)).and_then(|c| c.first().copied()).map_or(0., |c| c.0);
    let finished = d.until(4000, cx, |cx| readout(cx, tween).contains("finished 1")).await.is_some();
    d.frames(60, cx).await;
    let ended = frame_at(view, tween, cx).map(|f| circles(&f)).and_then(|c| c.first().copied()).map_or(0., |c| c.0);
    let after = timing(cx, tween);
    d.ok(
        "motion: f.to (a real click) moves its target every frame on its ease, calls onComplete, and the figure stops ticking",
        moved.is_some()
            && running
            && part_way > 70.
            && part_way < 650.
            && finished
            && (ended - 650.).abs() < 0.01
            && frames(cx) > before + 10
            && !after.pending
            && !after.animating,
        format!(
            "running {running}, x {part_way} then {ended}, {} frames, after {after:?}, readout {:?}",
            frames(cx) - before,
            readout(cx, tween)
        ),
    );

    // ----- a timeline: Play and Pause by real clicks, then its track dragged
    let first = frame_at(view, line, cx).and_then(|f| play_of(&f));
    let (play, _, _, scrub) = first.clone().unwrap_or_default();
    d.ok(
        "motion: f.play on a timeline is a play control with a scrub track at 0 of its length",
        scrub.is_some_and(|s| s.time == 0. && (s.duration - 3.4).abs() < 1e-6),
        format!("{first:?}"),
    );
    let play_button = control_bounds(d, view, &format!("explainer-f{line}-{play}-p"), cx).await;
    if let Some(b) = play_button {
        press(d, b.center(), cx);
    }
    d.frames(100, cx).await;
    let playing = frame_at(view, line, cx).and_then(|f| play_of(&f));
    d.frames(500, cx).await;
    let later = frame_at(view, line, cx).and_then(|f| play_of(&f));
    let was_animating = timing(cx, line).animating;
    if let Some(b) = control_bounds(d, view, &format!("explainer-f{line}-{play}-p"), cx).await {
        press(d, b.center(), cx);
    }
    d.frames(60, cx).await;
    let paused = frame_at(view, line, cx).and_then(|f| play_of(&f));
    d.frames(300, cx).await;
    let held = frame_at(view, line, cx).and_then(|f| play_of(&f));
    let time = |p: &Played| p.as_ref().and_then(|p| p.3).map_or(-1., |s| s.time);
    d.ok(
        "motion: Play (a real click) runs the timeline by the clock, its track following; Pause holds it and the figure stops ticking",
        playing.as_ref().is_some_and(|p| p.2 && p.1.contains("Pause"))
            && was_animating
            && time(&later) > time(&playing) + 0.2
            && paused.as_ref().is_some_and(|p| !p.2)
            && (time(&held) - time(&paused)).abs() < 1e-9
            && time(&paused) > 0.3
            && time(&paused) < 3.4
            && !timing(cx, line).pending,
        format!("{playing:?} → {later:?} → {paused:?} → {held:?}, timing {:?}", timing(cx, line)),
    );
    let track = control_bounds(d, view, &format!("explainer-f{line}-{play}-scrub"), cx).await;
    if let Some(b) = track {
        let y = b.center().y;
        drag(d, point(b.origin.x + b.size.width * 0.2, y), point(b.origin.x + b.size.width * 0.75, y), 12, cx).await;
    }
    let scrubbed = frame_at(view, line, cx);
    let at = scrubbed.as_ref().and_then(play_of);
    // The scan line (dashed) is (t − 1.4) / 1.4 of its way from 86 to 634 at t seconds.
    let sweep = scrubbed
        .as_ref()
        .and_then(|f| flat(&f.shapes).into_iter().find(|s| s["s"]["dash"] == json!("5 4")).map(|s| s["x1"].as_f64().unwrap_or(0.) as f32));
    let expected = 86. + (634. - 86.) * ((time(&at) as f32 - 1.4) / 1.4).clamp(0., 1.);
    d.ok(
        "motion: dragging the track (a real drag of the ui Slider) scrubs the timeline to that second, paused, and the drawing shows that moment",
        track.is_some() && (time(&at) - 2.55).abs() < 0.3 && at.as_ref().is_some_and(|p| !p.2) && sweep.is_some_and(|x| (x - expected).abs() < 1.) && readout(cx, line).contains("s of 3.4 s") && !timing(cx, line).pending,
        format!("track {track:?}, at {at:?}, the scan line at {sweep:?} (expected {expected}), readout {:?}", readout(cx, line)),
    );
    d.shot("explainer-motion-scrubbed", None, cx).await;
    if let Some(b) = control_bounds(d, view, &format!("explainer-f{line}-{play}-p"), cx).await {
        press(d, b.center(), cx);
    }
    let done =
        d.until(4000, cx, |cx| frame_at(view, line, cx).and_then(|f| play_of(&f)).is_some_and(|p| p.1.contains("Replay"))).await.is_some();
    d.frames(60, cx).await;
    let end = frame_at(view, line, cx).and_then(|f| play_of(&f));
    d.ok(
        "motion: played on from there it reaches its end, offers Replay, and the figure stops ticking",
        done && (time(&end) - 3.4).abs() < 1e-6 && !timing(cx, line).pending && !timing(cx, line).animating,
        format!("{end:?} {:?}", timing(cx, line)),
    );

    // ----- keyed shapes: sixty dots from a grid to a ring, sampled as they go
    let rearrange = frame_at(view, sixty, cx).and_then(|f| button_of(&f)).unwrap_or_default();
    let grid = frame_at(view, sixty, cx).map(|f| circles(&f)).unwrap_or_default();
    let button = control_bounds(d, view, &format!("explainer-f{sixty}-{rearrange}-b"), cx).await;
    d.frames(100, cx).await;
    let draws = |cx: &mut AsyncApp| {
        readout(cx, sixty).split("Drawn ").nth(1).and_then(|t| t.split(' ').next().and_then(|n| n.parse::<usize>().ok())).unwrap_or(0)
    };
    let (drawn_before, frames_before) = (draws(cx), frames(cx));
    let pressed = std::time::Instant::now();
    if let Some(b) = button {
        press(d, b.center(), cx);
    }
    // The ring it is going to: dot i at angle i / 60 of a turn from the top, 126 from (360, 150).
    let ring = |i: usize| {
        let a = i as f32 / 60. * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        (360. + 126. * a.cos(), 150. + 126. * a.sin())
    };
    // How far along dot 7 is, from its place in the grid to its place on the ring.
    let along = |cx: &mut AsyncApp| {
        frame_at(view, sixty, cx).map(|f| circles(&f)).filter(|c| c.len() == 60 && grid.len() == 60).map(|c| {
            let (from, to) = (grid[7], ring(7));
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            ((c[7].0 - from.0) * dx + (c[7].1 - from.1) * dy) / (dx * dx + dy * dy)
        })
    };
    let eased = |t: f32| if t < 0.5 { 4. * t * t * t } else { 1. - (2. * (1. - t)).powi(3) / 2. };
    // Each display frame timed (the engine's tick, the page's render, layout and paint), and where the dot is at about half the transition's 0.6 s.
    // (A draw that finds no display frame due costs nothing: the time is summed up to each frame that arrives.)
    let (mut costs, mut half, mut spent, mut seen) = (Vec::new(), None, 0f32, frames(cx));
    while pressed.elapsed().as_secs_f32() < 0.75 {
        let started = std::time::Instant::now();
        d.draw();
        spent += started.elapsed().as_secs_f32() * 1000.;
        let arrived = frames(cx);
        if arrived > seen {
            costs.push(spent);
            (spent, seen) = (0., arrived);
        }
        let elapsed = pressed.elapsed().as_secs_f32();
        if half.is_none() && elapsed >= 0.3 {
            half = along(cx).map(|p| (elapsed, p));
        }
        d.wait(4, cx).await;
    }
    d.frames(120, cx).await;
    let settled = frame_at(view, sixty, cx).map(|f| circles(&f)).unwrap_or_default();
    let on_ring = settled.len() == 60
        && settled.iter().enumerate().all(|(i, c)| (c.0 - ring(i).0).abs() < 0.01 && (c.1 - ring(i).1).abs() < 0.01 && c.2 == 5.);
    costs.sort_by(f32::total_cmp);
    let (median, worst) = (costs.get(costs.len() / 2).copied().unwrap_or(0.), costs.last().copied().unwrap_or(0.));
    log::info!(
        "learn: motion: a 60-shape keyed transition's frame (ticked, rendered and painted): median {median:.1} ms, worst {worst:.1} ms of {}",
        costs.len()
    );
    // The frame read was made at the tick before, and the press a draw before the clock was read: some slack each way.
    let mid_way = half.is_some_and(|(elapsed, p)| {
        p > eased(((elapsed - 0.15) / 0.6).clamp(0., 1.)) - 0.03 && p < eased((elapsed / 0.6).clamp(0., 1.)) + 0.03 && p > 0.1 && p < 0.99
    });
    d.ok(
        "motion: keyed shapes are mid-way after half their transition (on its ease) and settled after it, the draw function run once",
        button.is_some()
            && mid_way
            && on_ring
            && draws(cx) == drawn_before + 1
            && frames(cx) > frames_before + 8
            && !timing(cx, sixty).pending
            && !timing(cx, sixty).animating,
        format!(
            "half {half:?}, on the ring {on_ring}, drawn {} → {}, {} frames, {:?}",
            drawn_before,
            draws(cx),
            frames(cx) - frames_before,
            timing(cx, sixty)
        ),
    );
    d.ok(
        "motion: a 60-shape keyed transition's frame costs a few milliseconds (median at most 8 ms; 4 is the aim)",
        !costs.is_empty() && median <= 8.,
        format!("median {median:.1} ms, worst {worst:.1} ms of {}", costs.len()),
    );
    d.shot("explainer-motion-keyed", None, cx).await;

    // ----- a keyed stepper: a swap slides two bars past each other
    let texts = |frame: &Frame| {
        flat(&frame.shapes)
            .into_iter()
            .filter(|s| s["k"] == json!("text"))
            .map(|s| (s["spans"][0]["t"].as_str().unwrap_or("").to_owned(), s["x"].as_f64().unwrap_or(0.) as f32))
            .collect::<Vec<_>>()
    };
    let x_of = |cx: &mut AsyncApp, label: &str| {
        frame_at(view, sorting, cx).map(|f| texts(&f)).and_then(|t| t.into_iter().find(|(t, _)| t == label)).map_or(0., |t| t.1)
    };
    let stepper = frame_at(view, sorting, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Stepper { id, .. } = c { Some(id.clone()) } else { None }))
        .unwrap_or_default();
    let (five, two) = (x_of(cx, "5"), x_of(cx, "2"));
    let next = control_bounds(d, view, &format!("explainer-f{sorting}-{stepper}-next"), cx).await;
    let mut between = false;
    if let Some(b) = next {
        press(d, b.center(), cx);
        for _ in 0..40 {
            d.draw();
            let x = x_of(cx, "5");
            between |= x > five + 5. && x < two - 5.;
            d.wait(8, cx).await;
        }
    }
    d.frames(200, cx).await;
    d.ok(
        "motion: a keyed stepper's Next (a real click) slides the swapped bars to each other's places",
        next.is_some()
            && between
            && (x_of(cx, "5") - two).abs() < 0.01
            && (x_of(cx, "2") - five).abs() < 0.01
            && !timing(cx, sorting).pending,
        format!("5 at {five} → {}, 2 at {two} → {}, between {between}", x_of(cx, "5"), x_of(cx, "2")),
    );

    // ----- enter and leave: the hint fades out, the parts fade in, the keyed group moves
    let toggle = frame_at(view, entering, cx)
        .and_then(|f| f.controls.iter().find_map(|c| if let Control::Toggle { id, .. } = c { Some(id.clone()) } else { None }))
        .unwrap_or_default();
    with(d, view, cx, |p, _, cx| p.explainer_event(entering, json!({ "k": "input", "control": toggle, "value": true }), cx));
    d.frames(150, cx).await;
    let mid = frame_at(view, entering, cx);
    let fading = |frame: &Frame, word: &str| {
        flat(&frame.shapes).into_iter().find(|s| s["spans"][0]["t"] == json!(word)).map(|s| s["s"]["opacity"].as_f64().unwrap_or(1.))
    };
    let moving = mid.as_ref().and_then(|f| {
        f.shapes.iter().find(|s| s["k"] == json!("group") && s["matrix"].is_array()).map(|g| g["matrix"][4].as_f64().unwrap_or(0.))
    });
    d.frames(500, cx).await;
    let end = frame_at(view, entering, cx);
    d.ok(
        "motion: a keyed shape gone from the draw fades out, new ones fade in, and a keyed group slides with its children",
        mid.as_ref().is_some_and(|f| {
            fading(f, "one box").is_some_and(|o| o > 0. && o < 1.) && fading(f, "encoder").is_some_and(|o| o > 0. && o < 1.)
        }) && moving.is_some_and(|x| x > 60. && x < 260.)
            && end.as_ref().is_some_and(|f| fading(f, "one box").is_none() && fading(f, "encoder") == Some(1.))
            && !timing(cx, entering).pending,
        format!(
            "mid: hint {:?}, encoder {:?}, group at {moving:?}; end: hint {:?}",
            mid.as_ref().and_then(|f| fading(f, "one box")),
            mid.as_ref().and_then(|f| fading(f, "encoder")),
            end.as_ref().and_then(|f| fading(f, "one box"))
        ),
    );

    // ----- a view's handler gets the view's coordinates: a real click half-way across, a quarter down
    if let Some((origin, scale)) = drawn(cx, viewed) {
        reveal(d, view, origin.y + px(135. * scale), cx).await;
    }
    if let Some(at) = drawing_point(view, viewed, 20. + 230. * 0.5, 20. + 230. * 0.25, cx) {
        click_at(d, at, 1, false, cx).await;
    }
    d.ok(
        "motion: a click in a view reaches its handler in the view's coordinates",
        readout(cx, viewed).contains("Clicked at (5, 2.5)"),
        readout(cx, viewed),
    );
    let chart = frame_at(view, viewed, cx).map(|f| flat(&f.shapes).len()).unwrap_or(0);
    d.ok(
        "motion: a chart drawn in a view is in the view's group (it fits the view, not the drawing)",
        frame_at(view, viewed, cx).is_some_and(|f| {
            f.shapes.iter().filter(|s| s["k"] == json!("group") && s["matrix"].is_array()).count() == 2 && f.error.is_none()
        }) && chart > 20,
        format!("{chart} shapes"),
    );

    // ----- reduced motion: the engine is told, and a transition is at its end at once
    cx.update(|cx| cx.set_reduce_motion(true));
    d.frames(60, cx).await;
    if let Some(card) = card_of(view, sixty_card, cx) {
        reveal(d, view, card.origin.y + px(100.), cx).await;
    }
    let again = control_bounds(d, view, &format!("explainer-f{sixty}-{rearrange}-b"), cx).await;
    d.frames(60, cx).await;
    if let Some(b) = again {
        press(d, b.center(), cx);
    }
    let at_once = frame_at(view, sixty, cx).map(|f| circles(&f)).unwrap_or_default();
    // The spiral: dot i at angle 0.42 i, 14 + 2 i from the middle.
    let spiral =
        |i: usize| (360. + (14. + 2. * i as f32) * (0.42 * i as f32).cos(), 150. + (14. + 2. * i as f32) * (0.42 * i as f32).sin());
    let jumped = at_once.len() == 60
        && at_once.iter().enumerate().all(|(i, c)| (c.0 - spiral(i).0).abs() < 0.01 && (c.1 - spiral(i).1).abs() < 0.01);
    let still = !timing(cx, sixty).animating;
    cx.update(|cx| cx.set_reduce_motion(false));
    d.frames(60, cx).await;
    d.ok(
        "motion: under reduced motion (the app's setting, told to the engine) a transition is at its end in the frame of the change",
        again.is_some() && jumped && still,
        format!("jumped {jumped}, still {still}"),
    );

    // ----- the page's layout: a wide figure and a grid, at a wide and a narrow window
    let index = |id: &str, cx: &mut AsyncApp| place_of(view, id, cx).map_or(usize::MAX, |p| p.1);
    let (wide, plain, tiles) = (
        index("fig-wide", cx),
        index("fig-multiples", cx),
        ["fig-tile-a", "fig-tile-b", "fig-tile-c", "fig-tile-d"].map(|id| index(id, cx)),
    );
    let tile_place = place_of(view, "fig-tile-a", cx).map_or(0, |p| p.0);
    let mut laid = Vec::new();
    // The Learn pane is a part of the check's window: the window is sized for a pane of about 1450 pt, then about 520.
    let pane_now = look(view, cx, |p, _| p.width.get()).max(1.);
    for target in [1450., 520.] {
        let width = (1400. * target / pane_now).clamp(700., 4200.).round();
        resize(d, width, 900., cx).await;
        let pane = look(view, cx, |p, _| p.width.get());
        if let Some(b) = card_of(view, wide, cx) {
            reveal(d, view, b.origin.y + px(40.), cx).await;
        }
        d.frames(200, cx).await;
        let (wide_card, plain_card) = (card_of(view, wide, cx), card_of(view, plain, cx));
        let cards: Vec<Option<Bounds<Pixels>>> = tiles.iter().map(|i| card_of(view, *i, cx)).collect();
        // What the view should give: the page's column, the wide figure's room, the grid's cells.
        let avail = (pane.min(900.) - 52.).max(200.);
        let room = (pane - 52.).min(1280.).max(avail);
        let per_row = (((avail + 10.) / 210.).floor() as usize).clamp(1, 4);
        let cell = (avail - 10. * (per_row as f32 - 1.)) / per_row as f32;
        // (A card's place is recorded inside its 1 pt border: 2 pt less than the card.)
        let widths_ok = wide_card.is_some_and(|b| (f32::from(b.size.width) + 2. - room).abs() < 1.5)
            && plain_card.is_some_and(|b| (f32::from(b.size.width) + 2. - avail).abs() < 1.5);
        let centred =
            matches!((wide_card, plain_card), (Some(w), Some(p)) if (f32::from(w.center().x) - f32::from(p.center().x)).abs() < 1.);
        let cells_ok = cards.iter().all(|c| c.is_some_and(|b| (f32::from(b.size.width) + 2. - cell).abs() < 1.5));
        let rows_ok = cards.iter().enumerate().all(
            |(i, c)| matches!((c, cards[0]), (Some(b), Some(first)) if (i < per_row) == ((b.origin.y - first.origin.y).abs() < px(1.))),
        );
        // A figure in a cell sizes its drawing to the cell (scaled down, never up).
        let scale = drawn(cx, tile_place).map(|d| d.1);
        let inner = cell - 42.;
        let sized = scale.is_some_and(|s| (s - (inner / 200.).min(1.)).abs() < 0.01);
        laid.push((
            pane,
            widths_ok && centred && cells_ok && rows_ok && sized,
            format!(
                "window {width}: pane {pane}, wide card {:?} (room {room}), plain {:?} (column {avail}), {per_row} to a row of {cell}: {:?}, drawing scale {scale:?}",
                wide_card.map(|b| (b.origin.x, b.size.width)),
                plain_card.map(|b| (b.origin.x, b.size.width)),
                cards.iter().map(|c| c.map(|b| (b.origin.x, b.origin.y, b.size.width))).collect::<Vec<_>>()
            ),
        ));
    }
    resize(d, 1400., 900., cx).await;
    d.ok("motion: in a wide window figure.wide leaves the page's column, centred on it, and the grid has four figures to a row, each drawing sized to its cell", laid.first().is_some_and(|l| l.1 && l.0 > 1000.), laid.first().map(|l| l.2.clone()).unwrap_or_default());
    d.ok(
        "motion: in a narrow window the wide figure is the column's width and the grid has fewer to a row, none narrower than 200 pt",
        laid.get(1).is_some_and(|l| l.1 && l.0 < 760.),
        laid.get(1).map(|l| l.2.clone()).unwrap_or_default(),
    );

    // ----- idle again: no figure waits for time, and no frame arrives
    d.frames(700, cx).await;
    let (waiting, before) = (busy(cx), frames(cx));
    d.frames(400, cx).await;
    let later_problems = look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.live.problems.borrow().clone()).unwrap_or_default());
    d.ok(
        "motion: once everything has settled no figure is ticked and no frame arrives",
        waiting.is_empty() && frames(cx) == before,
        format!("pending {waiting:?}, {} frames", frames(cx) - before),
    );
    d.ok("motion: no figure raised a problem while it was acted on", later_problems.is_empty(), format!("{later_problems:?}"));
    pictures(
        vault,
        &path,
        "motion",
        &[
            ("wide-1500", "#fig-wide", 1500.),
            ("grid-1500", "#grid-three", 1500.),
            ("grid-640", "#grid-three", 640.),
            ("top-960", "top", 960.),
        ],
        cx,
    )
    .await;
}

/// Format version 4's kits (docs/learn-visuals.md, phase 3): the kits
/// sampler drawn, every interactive figure driven (steppers, choices,
/// sliders, buttons), and painted. Its pictures are the gallery
/// (`NOTOLIBRA_LEARN_PICTURES`).
pub async fn sampler_kits(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Version 4's kits.html"), learn::explainer::V4_KITS_SAMPLER);
    let _ = learn::explainer::install_runtime(&content);
    d.frames(700, cx).await;
    let path = format!("{folder}/Version 4's kits.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(10_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(400, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "kits: the sampler draws in the format (no problems), every figure mounted",
        loaded
            && report.as_ref().is_some_and(|r| r.programs == 23 && r.mounted == r.programs && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    log::info!(
        "learn: kits: the sampler's {} figures ran and mounted in {:.1} ms",
        report.as_ref().map_or(0, |r| r.programs),
        report.as_ref().map_or(0., |r| r.millis)
    );
    let programs = report.as_ref().map_or(0, |r| r.programs);
    // Every kit drew something.
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let empty: Vec<usize> =
        frames.iter().enumerate().filter(|(_, f)| f.as_ref().is_none_or(|f| f.shapes.len() < 3)).map(|(i, _)| i).collect();
    d.ok("kits: every figure has a drawing", empty.is_empty() && frames.len() == 23, format!("empty: {empty:?}"));
    // The graph is laid out once: drawing it again gives the same places.
    if let Some((machine, _)) = place_of(view, "fig-machine", cx) {
        let rects = |cx: &mut AsyncApp| {
            frame_at(view, machine, cx)
                .map(|f| {
                    flat(&f.shapes)
                        .into_iter()
                        .filter(|s| s["k"] == json!("rect"))
                        .map(|s| (s["x"].as_f64().unwrap_or(0.), s["y"].as_f64().unwrap_or(0.)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let before = rects(cx);
        with(d, view, cx, |p, _, cx| p.explainer_event(machine, json!({ "k": "redraw" }), cx));
        d.frames(60, cx).await;
        d.ok(
            "kits: a laid-out graph drawn again is where it was (laid out once, nothing random)",
            !before.is_empty() && rects(cx) == before,
            format!("{} boxes", before.len()),
        );
    }
    // Every control of every figure worked: steppers to their ends, choices, sliders, buttons.
    let mut log = Vec::new();
    let (driven, actions, stopped) = drive_figures(d, view, "Version 4's kits.html", &mut log, cx).await;
    d.frames(500, cx).await;
    let problems = look(view, cx, |p, _| p.explainer.as_ref().map(|e| e.live.problems.borrow().clone()).unwrap_or_default());
    d.ok(
        "kits: every interactive figure driven through its controls, none stopping and none raising a problem",
        driven >= 6 && stopped.is_empty() && problems.is_empty(),
        format!("{driven} figures, {actions} actions; stopped {stopped:?}; problems {problems:?}"),
    );
    let waiting: Vec<usize> =
        (0..programs).filter(|place| look(view, cx, |p, _| p.explainer_timing_for_test(*place)).is_some_and(|t| t.pending)).collect();
    d.ok("kits: their transitions over, no figure is ticked", waiting.is_empty(), format!("pending {waiting:?}"));
    // Painted: the first graph's card has its shapes' colours in the window's picture.
    with(d, view, cx, |p, _, cx| p.scroll_explainer_for_test(0., cx));
    d.frames(200, cx).await;
    let card = place_of(view, "fig-layered", cx).and_then(|(_, index)| card_of(view, index, cx));
    let painted = card.and_then(|b| window_picture(d, cx).map(|(image, scale)| region(&image, scale, b)));
    d.ok(
        "kits: the laid-out graph is painted in the window (many colours, its blue outline among them)",
        painted.is_some_and(|(colours, blue, _)| colours > 12 && blue > 2),
        format!("{painted:?}"),
    );
    d.shot("explainer-kits", None, cx).await;
    pictures(vault, &path, "kits", &[("top-960", "top", 960.)], cx).await;
}
