//! The interface's hover check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_UI_HOVER_TEST=1`), in a hidden window: sweeps the pointer with
//! mouse-moved events through gpui's own dispatch (where AppKit's handler
//! ends; a hidden window's AppKit doesn't route synthetic moves to gpui),
//! 8 ms apart as a mouse reports them, along
//! the ribbon, the tab row and the Files list, where every item highlights on
//! hover and most change the cursor. For each move it times AppKit's dispatch
//! (the cursor is decided there, from the last frame) and, when the move
//! changed a hover, the frame that shows it: the work between the pointer
//! entering or leaving an item and its highlight changing. A hidden window
//! gets no display-link callbacks, so the check draws each frame itself, as
//! the display link would right after the move.
//!
//! Fails when a hover's frame work (building, prepainting and painting,
//! what the app and gpui do) takes longer than [`BUDGET_MS`] at p95, well
//! inside a 120 Hz refresh, so a highlight lands on the next one; and when a ribbon
//! button doesn't show the pointing hand. The frame's wall time, presenting
//! included, is logged beside it: in a hidden window the compositor runs
//! without the display, and one transition in the Files list waits ~15 ms
//! on the GPU queue there (October 30, 2026; not explained).
//!
//! Options: `NOTOLIBRA_UI_HOVER_PASSES` (sweeps each way, default 4),
//! `NOTOLIBRA_UI_HOVER_TABS` / `NOTOLIBRA_UI_HOVER_LINES` (notes opened
//! first, and their length), `NOTOLIBRA_UI_HOVER_TOGGLE=x,y:x,y` with
//! `NOTOLIBRA_UI_HOVER_DWELL` (one hover change back and forth, for a
//! profiler). The log names, per sweep, the views built again and why
//! (`gpui::take_render_log`, `take_rebuild_reasons`) and what notified.

use crate::capture::mac;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// A hover's frame, p95, in ms.
/// (A pane divider's hover still builds the workspace again, ~4.6 ms: its
/// highlight is a deferred draw over pages, which keeps the workspace from
/// being spliced around a change.)
pub const BUDGET_MS: f64 = 5.;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

fn stats(name: &str, values: &mut [f64]) -> f64 {
    if values.is_empty() {
        log::info!("ui-hover: {name}: none");
        return 0.;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    log::info!("ui-hover: {name}: n {} p50 {:.2} p95 {:.2} max {:.2} ms", values.len(), at(0.5), at(0.95), at(1.));
    at(0.95)
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms: u64| executor.timer(Duration::from_millis(ms));
    timer(1500).await;
    let Some(ns) = mac::ns_window_of(window, cx) else {
        log::error!("ui-hover: no window");
        return;
    };
    let _ = window.update(cx, |_, window, _| window.resize(size(px(1400.), px(900.))));
    timer(500).await;
    // `NOTOLIBRA_UI_HOVER_TABS=n`: n more notes open as tabs first, for a
    // workspace closer to one in daily use.
    let tabs: usize = std::env::var("NOTOLIBRA_UI_HOVER_TABS").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    if tabs > 0 {
        let vault = cx.update(|cx| workspace.read(cx).vault().to_owned());
        for i in 0..tabs {
            let path = vault.join(format!("Hover note {i}.md"));
            let lines: usize = std::env::var("NOTOLIBRA_UI_HOVER_LINES").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
            let body: String = (0..lines).map(|l| format!("- Line {l} of note {i}, with a [[link]] and **bold** text.\n")).collect();
            let _ = std::fs::write(&path, format!("# Note {i}\n\n{body}"));
            let _ = window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| ws.open_file(&path, true, window, cx)));
            timer(150).await;
        }
        timer(800).await;
    }
    // Files open, so its rows can be hovered.
    let _ = window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| ws.open_files(window, cx)));
    timer(800).await;
    mac::draw_frame(ns);
    if let Some(dir) = std::env::var_os("NOTOLIBRA_CAPTURE").map(std::path::PathBuf::from).and_then(|p| p.parent().map(|d| d.to_owned())) {
        let _ = mac::save_window_png(ns, &dir.join("ui-hover-layout.png"));
    }

    if let Some(note) = cx.update(|cx| workspace.read(cx).first_note()) {
        let editor = cx.update(|cx| note.read(cx).editor());
        log::info!("ui-hover: note pane is {:?}, its editor {:?}", note.entity_id(), editor.entity_id());
    }

    // `NOTOLIBRA_UI_HOVER_TOGGLE=x,y:x,y`: back and forth between two
    // points, for a profiler to see one hover change's frame.
    if let Some(points) = std::env::var("NOTOLIBRA_UI_HOVER_TOGGLE").ok() {
        let parse = |p: &str| -> Option<(f32, f32)> {
            let (x, y) = p.split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        };
        let pair: Vec<(f32, f32)> = points.split(':').filter_map(parse).collect();
        let mut frames = Vec::new();
        let dwell: u64 = std::env::var("NOTOLIBRA_UI_HOVER_DWELL").ok().and_then(|n| n.parse().ok()).unwrap_or(8);
        let count = if dwell > 100 { 20 } else { 400 };
        for i in 0..count {
            let (x, y) = pair[i % pair.len()];
            let event = PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            });
            let _ = window.update(cx, |_, window, cx| {
                window.dispatch_event(event, cx);
            });
            let drawn = Instant::now();
            mac::draw_frame(ns);
            frames.push(ms(drawn.elapsed()));
            if dwell > 100 {
                // Frames the dwell itself brings (a tooltip appearing), drawn as the display would.
                let mut waited = 0;
                while waited < dwell {
                    timer(16).await;
                    waited += 16;
                    let dirty = window.update(cx, |_, window, _| window.needs_draw_for_test()).unwrap_or(false);
                    if dirty {
                        let drawn = Instant::now();
                        mac::draw_frame(ns);
                        log::info!("ui-hover: frame {waited} ms into the dwell at ({x}, {y}): {:.1} ms", ms(drawn.elapsed()));
                    }
                }
            } else {
                timer(8).await;
            }
        }
        stats("toggle frames", &mut frames);
        return;
    }

    // (name, from, to): window-content points, top-left origin.
    let sweeps: [(&str, (f64, f64), (f64, f64)); 4] = [
        ("ribbon", (22., 60.), (22., 760.)),
        ("tab row", (90., 22.), (1380., 22.)),
        ("files list", (160., 110.), (160., 760.)),
        ("files list, across", (70., 260.), (380., 260.)),
    ];
    let mut failed = Vec::new();
    let only = std::env::var("NOTOLIBRA_UI_HOVER_ONLY").ok();
    for (name, from, to) in sweeps {
        if only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let steps = 90;
        let mut dispatch = Vec::new();
        let mut hover_frames = Vec::new();
        let mut hover_work = Vec::new();
        let mut idle_frames = Vec::new();
        let mut changes = 0;
        let mut renders: std::collections::HashMap<&'static str, (usize, f64)> = Default::default();
        let mut names: std::collections::HashMap<EntityId, &'static str> = Default::default();
        let mut reasons: std::collections::BTreeMap<String, usize> = Default::default();
        gpui_kit::set_hover_log(true);
        let passes = std::env::var("NOTOLIBRA_UI_HOVER_PASSES").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
        for pass in 0..passes {
            for step in 0..=steps {
                let t = if pass % 2 == 0 { step as f64 / steps as f64 } else { 1. - step as f64 / steps as f64 };
                let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                let sent = Instant::now();
                let event = PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x as f32), px(y as f32)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                });
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(event, cx);
                });
                dispatch.push(ms(sent.elapsed()));
                let dirty = window.update(cx, |_, window, _| window.needs_draw_for_test()).unwrap_or(false);
                if pass == 0 && step % 15 == 0 {
                    let (mouse, requests) =
                        window.update(cx, |_, window, _| (window.mouse_position(), window.cursor_requests_for_test())).unwrap_or_default();
                    log::info!("ui-hover: {name} at ({x:.0}, {y:.0}): gpui mouse {mouse:?}, dirty {dirty}, cursor requests {requests:?}");
                }
                gpui_kit::set_render_log(dirty);
                let phases_before = window.update(cx, |_, window, _| window.frame_phase_totals()).unwrap_or_default();
                let drawn = Instant::now();
                mac::draw_frame(ns);
                let frame = ms(drawn.elapsed());
                let phases_after = window.update(cx, |_, window, _| window.frame_phase_totals()).unwrap_or_default();
                let phases =
                    (ms(phases_after.0 - phases_before.0), ms(phases_after.1 - phases_before.1), ms(phases_after.2 - phases_before.2));
                let rendered = gpui_kit::take_render_log();
                let frame_reasons = gpui_kit::take_rebuild_reasons();
                if frame > 10. {
                    let views: Vec<String> =
                        rendered.iter().map(|(v, _, t)| format!("{} {:.1}", v.rsplit("::").next().unwrap_or(v), ms(*t))).collect();
                    log::info!(
                        "ui-hover: {name}: slow frame {frame:.1} ms (build {:.1}, prepaint {:.1}, paint {:.1}) at ({x:.0}, {y:.0}), dirty {dirty}: rendered {views:?}, built again: {frame_reasons:?}",
                        phases.0,
                        phases.1,
                        phases.2
                    );
                }
                for why in frame_reasons {
                    *reasons.entry(why).or_insert(0usize) += 1;
                }
                for &(view, entity, _) in &rendered {
                    names.insert(entity, view);
                }
                for (view, _, took) in rendered {
                    let entry = renders.entry(view).or_insert((0usize, 0f64));
                    entry.0 += 1;
                    entry.1 += ms(took);
                }
                gpui_kit::set_render_log(false);
                if dirty {
                    changes += 1;
                    hover_frames.push(frame);
                    hover_work.push(phases.0 + phases.1 + phases.2);
                } else {
                    idle_frames.push(frame);
                }
                timer(8).await;
            }
        }
        log::info!("ui-hover: {name}: {changes} moves changed a hover");
        let mut targets: std::collections::BTreeMap<String, usize> = Default::default();
        for (view, bounds, _) in gpui_kit::take_hover_log() {
            let kind = names.get(&view).copied().unwrap_or("?");
            *targets
                .entry(format!(
                    "{} notified for {:.0}x{:.0} at ({:.0}, {:.0})",
                    kind.rsplit("::").next().unwrap_or(kind),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y)
                ))
                .or_default() += 1;
        }
        let mut notifies: std::collections::BTreeMap<String, usize> = Default::default();
        for (entity, at) in gpui_kit::take_notify_log() {
            let kind = names.get(&entity).copied().unwrap_or("?");
            *notifies
                .entry(format!(
                    "{} from {}:{}",
                    kind.rsplit("::").next().unwrap_or(kind),
                    at.file().rsplit("/src/").next().unwrap_or(at.file()),
                    at.line()
                ))
                .or_default() += 1;
        }
        for (global, at) in gpui_kit::take_global_log() {
            *notifies
                .entry(format!(
                    "global {} from {}:{}",
                    global.rsplit("::").next().unwrap_or(global),
                    at.file().rsplit("/src/").next().unwrap_or(at.file()),
                    at.line()
                ))
                .or_default() += 1;
        }
        for (what, count) in &notifies {
            log::info!("ui-hover: {name}: notify {what} {count}x");
        }
        gpui_kit::set_hover_log(false);
        for (target, count) in targets.iter().take(12) {
            log::info!("ui-hover: {name}: hover {target} ({count}x)");
        }
        for (entity, view) in &names {
            log::info!("ui-hover: {name}: view {entity:?} is {}", view.rsplit("::").next().unwrap_or(view));
        }
        for (why, count) in &reasons {
            log::info!("ui-hover: {name}: built again ({why}) {count}x");
        }
        let mut by_time: Vec<_> = renders.into_iter().collect();
        by_time.sort_by(|a, b| b.1.1.partial_cmp(&a.1.1).unwrap());
        for (view, (count, total)) in by_time.iter().take(8) {
            log::info!("ui-hover: {name}: rendered {view} {count} times, {total:.1} ms in all ({:.2} ms each)", total / *count as f64);
        }
        stats(&format!("{name}: dispatch (cursor decided)"), &mut dispatch);
        stats(&format!("{name}: frame after a hover change, wall time"), &mut hover_frames);
        let p95 = stats(&format!("{name}: frame work after a hover change"), &mut hover_work);
        stats(&format!("{name}: frame with nothing changed"), &mut idle_frames);
        if p95 > BUDGET_MS {
            failed.push(format!("{name} {p95:.1} ms"));
        }
    }
    for trace in gpui_kit::take_ambient_traces() {
        log::info!("ui-hover: ambient read: {trace}");
    }
    // Buttons show the pointing hand: a ribbon button's middle.
    let event = PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(22.), px(140.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    let cursor = window
        .update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
            window.cursor_style_for_test(cx)
        })
        .ok();
    if cursor != Some(CursorStyle::PointingHand) {
        failed.push(format!("a ribbon button's cursor is {cursor:?}"));
    }
    if failed.is_empty() {
        log::info!("ui-hover: PASS every hover's frame work p95 under {BUDGET_MS} ms");
    } else {
        log::error!("ui-hover: FAIL hover frame work over {BUDGET_MS} ms at p95: {}", failed.join(", "));
    }
}
