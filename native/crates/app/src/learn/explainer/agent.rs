//! Learn's own view of an explainer, for agents (`view_explainer` and
//! `explainer_figure`, docs/learn-explainer-native.md → Agents' view).
//!
//! - **Drawn as the learner sees it:** a Learn pane in a window that is never
//!   shown draws the page, and the picture comes from gpui's scene
//!   (`Window::render_to_image`, the `scene-image` patch in vendor/README.md),
//!   so nothing appears on screen and nothing depends on the display.
//! - **Nothing of the learner's changes:** the pane is an agent view
//!   (`LearnPane::agent_view`): it starts each page as a first reading and
//!   keeps no place, ticks or last lesson.
//! - **One view per chat:** a chat's figures keep their state between calls,
//!   so an action's result can be looked at; a page whose file changed is
//!   read again from its start. A view unused for ten minutes is closed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::*;
use learn::explainer::doc::Block;
use serde_json::{Map, Value, json};

use super::engine::{Control, Frame, Mounted};
use crate::app_tools::{Call, ToolResult};
use crate::learn::LearnPane;

/// The view's size by default: a wide Learn pane, in points.
pub const WIDTH: f32 = 960.;
const HEIGHT: f32 = 1100.;
/// A view unused this long is closed.
const IDLE: Duration = Duration::from_secs(600);
/// The longest a page may take to read and run.
const LOAD: Duration = Duration::from_secs(20);

struct View {
    window: AnyWindowHandle,
    pane: Entity<LearnPane>,
    path: String,
    /// The file's and its lesson's `components.js`'s modification times when read.
    stamp: (Option<SystemTime>, Option<SystemTime>),
    width: f32,
    used: Instant,
}

#[derive(Default)]
struct Views(HashMap<String, View>);

impl Global for Views {}

/// Windows never shown (agents' views, visual previews): closing one isn't
/// the user closing the app (`main.rs` quits when a window closes).
#[derive(Default)]
struct HiddenWindows(std::collections::HashSet<WindowId>);

impl Global for HiddenWindows {}

fn mark_hidden(window: AnyWindowHandle, cx: &mut App) {
    cx.default_global::<HiddenWindows>().0.insert(window.window_id());
}

/// Whether a window that just closed was one never shown (and forgets it).
pub fn closed_hidden(window: WindowId, cx: &mut App) -> bool {
    cx.default_global::<HiddenWindows>().0.remove(&window)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn stamp(vault: &Path, path: &str) -> (Option<SystemTime>, Option<SystemTime>) {
    let full = vault.join(path);
    let components = full.parent().map(|p| p.join(learn::explainer::COMPONENTS_FILE));
    (modified(&full), components.as_deref().and_then(modified))
}

async fn wait(ms: u64, cx: &mut AsyncApp) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// The pane's state, read.
fn look<R>(pane: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane) -> R) -> R {
    cx.update(|cx| f(pane.read(cx)))
}

fn act<R>(pane: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&mut LearnPane, &mut Context<LearnPane>) -> R) -> R {
    cx.update(|cx| pane.update(cx, f))
}

/// Draws the view's window once: animating figures ticked first, as the
/// display would (a window never shown gets no display frames).
fn draw(window: AnyWindowHandle, pane: &Entity<LearnPane>, cx: &mut AsyncApp) {
    act(pane, cx, |p, cx| {
        let playing: Vec<usize> = p.explainer.as_ref().map(|e| e.live.animating.iter().copied().collect()).unwrap_or_default();
        for place in playing {
            p.tick_figure(place, cx);
        }
        cx.notify();
    });
    let _ = window.update(cx, |_, window, cx| {
        let arena = window.draw(cx);
        arena.clear(cx);
    });
}

/// Draws for `ms`, so layout, pictures, math and readouts' fades settle.
async fn settle(window: AnyWindowHandle, pane: &Entity<LearnPane>, ms: u64, cx: &mut AsyncApp) {
    let start = Instant::now();
    loop {
        draw(window, pane, cx);
        if start.elapsed() >= Duration::from_millis(ms) {
            break;
        }
        wait(16, cx).await;
    }
}

/// The chat's view with `path` open and run: made, or read again when the
/// file changed, `fresh` was asked or the width differs.
async fn ready(key: &str, vault: &Path, path: &str, width: Option<f32>, fresh: bool, cx: &mut AsyncApp) -> Result<(AnyWindowHandle, Entity<LearnPane>), String> {
    if !vault.join(path).is_file() {
        return Err(format!("There is no explainer at {path}."));
    }
    let now = stamp(vault, path);
    let existing = cx.update(|cx| {
        let views = cx.default_global::<Views>();
        views.0.get_mut(key).map(|v| {
            v.used = Instant::now();
            (v.window, v.pane.clone(), v.path.clone(), v.stamp, v.width)
        })
    });
    let wanted = width.unwrap_or_else(|| existing.as_ref().map_or(WIDTH, |e| e.4));
    let (window, pane) = match existing {
        Some((window, pane, open, kept, w)) if (w - wanted).abs() < 0.5 => {
            let same = open == path && kept == now && !fresh && look(&pane, cx, |p| p.explainer.as_ref().is_some_and(|e| e.loaded.is_some()));
            if same {
                return Ok((window, pane));
            }
            (window, pane)
        }
        Some((window, ..)) => {
            close(key, window, cx);
            open(key, wanted, cx)?
        }
        None => open(key, wanted, cx)?,
    };
    // Read and run from its start.
    act(&pane, cx, |p, cx| {
        p.explainer = None;
        p.open_native_explainer(path, cx);
    });
    let start = Instant::now();
    loop {
        draw(window, &pane, cx);
        let (loaded, error) = look(&pane, cx, |p| p.explainer.as_ref().map_or((false, None), |e| (e.loaded.is_some(), e.error.clone())));
        if let Some(error) = error {
            return Err(error);
        }
        if loaded {
            break;
        }
        if start.elapsed() > LOAD {
            return Err(format!("{path} took over {} s to read and run.", LOAD.as_secs()));
        }
        wait(30, cx).await;
    }
    cx.update(|cx| {
        if let Some(view) = cx.default_global::<Views>().0.get_mut(key) {
            view.path = path.to_owned();
            view.stamp = now;
        }
    });
    settle(window, &pane, 500, cx).await;
    Ok((window, pane))
}

/// A new view: a Learn pane in a window that is never shown.
fn open(key: &str, width: f32, cx: &mut AsyncApp) -> Result<(AnyWindowHandle, Entity<LearnPane>), String> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(-30000.), px(-30000.)), size(px(width), px(HEIGHT))))),
        focus: false,
        show: false,
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut pane = LearnPane::new(None, &Map::new(), window, cx);
                pane.agent_view = true;
                pane
            })
        })
    });
    let (window, pane) = opened.map_err(|e| format!("Learn's view couldn't be made: {e}"))?;
    cx.update(|cx| mark_hidden(window, cx));
    let key_owned = key.to_owned();
    cx.update(|cx| {
        cx.default_global::<Views>().0.insert(key_owned.clone(), View { window, pane: pane.clone(), path: String::new(), stamp: (None, None), width, used: Instant::now() });
        // Closed once unused for a while.
        cx.spawn(async move |cx: &mut AsyncApp| {
            loop {
                wait(60_000, cx).await;
                let idle = cx.update(|cx| cx.default_global::<Views>().0.get(&key_owned).map(|v| (v.window, v.used.elapsed() > IDLE)));
                match idle {
                    Some((w, true)) if w == window => {
                        close(&key_owned, window, cx);
                        break;
                    }
                    Some((w, _)) if w == window => {}
                    _ => break,
                }
            }
        })
        .detach();
    });
    Ok((window, pane))
}

fn close(key: &str, window: AnyWindowHandle, cx: &mut AsyncApp) {
    cx.update(|cx| {
        let views = cx.default_global::<Views>();
        if views.0.get(key).is_some_and(|v| v.window == window) {
            views.0.remove(key);
        }
    });
    let _ = window.update(cx, |_, window, _| window.remove_window());
}

/// The window as a PNG at one pixel a point, cropped to `crop` (window points).
fn picture(window: AnyWindowHandle, crop: Option<Bounds<Pixels>>, cx: &mut AsyncApp) -> Result<(Vec<u8>, u32, u32), String> {
    let (image, scale) = window
        .update(cx, |_, window, _| (window.render_to_image(), window.scale_factor()))
        .map_err(|e| format!("Learn's view is gone: {e}"))?;
    let image = image.map_err(|e| format!("Learn's view couldn't be pictured: {e:#}"))?;
    let (w, h) = (image.width(), image.height());
    let mut image = match crop {
        Some(b) => {
            let x = (f32::from(b.origin.x) * scale).max(0.) as u32;
            let y = (f32::from(b.origin.y) * scale).max(0.) as u32;
            let (x, y) = (x.min(w.saturating_sub(1)), y.min(h.saturating_sub(1)));
            let cw = ((f32::from(b.size.width) * scale) as u32).min(w - x).max(1);
            let ch = ((f32::from(b.size.height) * scale) as u32).min(h - y).max(1);
            image::imageops::crop_imm(&image, x, y, cw, ch).to_image()
        }
        None => image,
    };
    if scale > 1. {
        let (nw, nh) = (((image.width() as f32) / scale).round().max(1.) as u32, ((image.height() as f32) / scale).round().max(1.) as u32);
        image = image::imageops::resize(&image, nw, nh, image::imageops::FilterType::Triangle);
    }
    let (pw, ph) = (image.width(), image.height());
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image).to_rgb8().write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((png.into_inner(), pw, ph))
}

fn with_picture(text: String, png: Vec<u8>, folder: Option<PathBuf>, title: &str) -> ToolResult {
    let mut text = text;
    if let Some(folder) = folder {
        match crate::app_tools::browser::picture::save(&folder, &png, title) {
            Ok(saved) => text = format!("{text}\n{saved}"),
            Err(error) => return ToolResult::failed(error),
        }
    }
    use base64::Engine as _;
    ToolResult::ok(text).with_image("image/png", base64::engine::general_purpose::STANDARD.encode(png))
}

// ---- reading the page ----

/// HTML as plain text (a readout, a button's label).
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace("&quot;", "\"").replace("&#39;", "'");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(text: &str, n: usize) -> String {
    if text.chars().count() <= n { text.to_owned() } else { format!("{}…", text.chars().take(n).collect::<String>()) }
}

/// A figure program's name for agents: "Figure 3", its id, or its place.
fn figure_name(doc: &learn::explainer::doc::Doc, place: usize) -> String {
    let Some(script) = doc.figures.get(place) else { return format!("program {}", place + 1) };
    match (script.number, &script.id) {
        (Some(n), Some(id)) => format!("Figure {n} (#{id})"),
        (Some(n), None) => format!("Figure {n}"),
        (None, Some(id)) => format!("#{id} (unnumbered)"),
        (None, None) => format!("unnumbered figure {}", place + 1),
    }
}

/// The figure program a name means: "3", "Figure 3", "#id" or "id".
fn find_figure(doc: &learn::explainer::doc::Doc, name: &str) -> Result<usize, String> {
    let name = name.trim();
    let bare = name.trim_start_matches('#');
    let number = name.trim_start_matches("Figure").trim_start_matches("figure").trim().parse::<usize>().ok();
    doc.figures
        .iter()
        .position(|s| s.id.as_deref() == Some(bare) || (number.is_some() && s.number == number))
        .ok_or_else(|| {
            let known: Vec<String> = (0..doc.figures.len()).map(|p| figure_name(doc, p)).collect();
            format!("No figure program is named {name}. The page's figure programs: {}.", if known.is_empty() { "none".into() } else { known.join(", ") })
        })
}

/// A control as agents name and act on it.
fn control_line(control: &Control) -> Option<String> {
    Some(match control {
        Control::Button { id, label, disabled, on } => format!("button `{id}` “{}”{}{}", plain(label), if *disabled { ", disabled" } else { "" }, if *on { ", on" } else { "" }),
        Control::Slider { id, label, min, max, value, .. } => format!("slider `{id}` “{}” at {value} (from {min} to {max})", plain(label)),
        Control::Choice { id, label, options, value } => {
            let options: Vec<String> = options.iter().map(|(v, l)| if v == value { format!("[{}]", plain(l)) } else { plain(l) }).collect();
            format!("choice `{id}`{}: {}", label.as_deref().map(|l| format!(" “{}”", plain(l))).unwrap_or_default(), options.join(" · "))
        }
        Control::Toggle { id, label, value } => format!("toggle `{id}` “{}” {}", plain(label), if *value { "on" } else { "off" }),
        Control::Input { id, label, value, .. } => format!("text field `{id}` “{}”: {value:?}", plain(label)),
        Control::Stepper { id, value, count, word } => format!("stepper `{id}`: {} {} of {} (`next`, `back`)", if word.is_empty() { "step" } else { word }, *value as i64 + 1, *count as i64),
        Control::Play { id, label, playing, .. } => format!("play button `{id}` “{}”{}", plain(label), if *playing { ", playing" } else { "" }),
        Control::Unknown => return None,
    })
}

fn control_id(control: &Control) -> Option<&str> {
    match control {
        Control::Button { id, .. } | Control::Slider { id, .. } | Control::Choice { id, .. } | Control::Toggle { id, .. } | Control::Input { id, .. } | Control::Stepper { id, .. } | Control::Play { id, .. } => Some(id),
        Control::Unknown => None,
    }
}

fn control_label(control: &Control) -> String {
    match control {
        Control::Button { label, .. } | Control::Slider { label, .. } | Control::Toggle { label, .. } | Control::Input { label, .. } | Control::Play { label, .. } => plain(label),
        Control::Choice { label, .. } => label.as_deref().map(plain).unwrap_or_default(),
        Control::Stepper { word, .. } => word.clone(),
        Control::Unknown => String::new(),
    }
}

/// The drawing's drag handles, in paint order: (handle id, where it is in
/// the drawing's coordinates, if its shape says).
fn handles(frame: &Frame) -> Vec<(Value, Option<(f32, f32)>)> {
    fn walk(shape: &Value, dx: f32, dy: f32, out: &mut Vec<(Value, Option<(f32, f32)>)>) {
        let num = |k: &str| shape.get(k).and_then(Value::as_f64).map(|v| v as f32);
        let (mut dx, mut dy) = (dx, dy);
        if let Some(t) = shape.get("transform").and_then(|t| t.get("translate")).and_then(Value::as_array) {
            dx += t.first().and_then(Value::as_f64).unwrap_or(0.) as f32;
            dy += t.get(1).and_then(Value::as_f64).unwrap_or(0.) as f32;
        }
        if let Some(handle) = shape.get("drag").filter(|h| !h.is_null()) {
            let at = match shape.get("k").and_then(Value::as_str) {
                Some("circle") => num("cx").zip(num("cy")),
                Some("ellipse") => num("cx").zip(num("cy")),
                Some("rect") => num("x").zip(num("y")).map(|(x, y)| (x + num("w").unwrap_or(0.) / 2., y + num("h").unwrap_or(0.) / 2.)),
                Some("text") | Some("math") => num("x").zip(num("y")),
                Some("group") => Some((0., 0.)),
                _ => None,
            };
            out.push((handle.clone(), at.map(|(x, y)| (x + dx, y + dy))));
        }
        for child in shape.get("children").and_then(Value::as_array).into_iter().flatten() {
            walk(child, dx, dy, out);
        }
    }
    let mut out = Vec::new();
    for shape in &frame.shapes {
        walk(shape, 0., 0., &mut out);
    }
    out
}

/// Why a figure stopped, in a line: the error's message and where in the
/// figure's script. QuickJS's stack has no message, so it comes from the
/// problem the run reported for the figure (as `page.rs` names it).
fn stopped(loaded: &super::page::Loaded, place: usize, error: &str) -> String {
    let lines: Vec<&str> = error.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let message = lines.iter().find(|l| !l.starts_with("at ")).map(|l| (*l).to_owned()).or_else(|| {
        let script = loaded.doc.figures.get(place)?;
        let name = script.id.as_ref().map_or_else(|| format!("figure {}", script.figure + 1), |id| format!("figure #{id}"));
        loaded.problems.iter().find_map(|p| p.strip_prefix(&format!("{name}: ")).map(str::to_owned))
    });
    let at = lines.iter().find(|l| l.contains("(figure ")).and_then(|l| l.rsplit_once("(figure ")).map(|(_, rest)| format!(" (at figure {}", rest));
    format!("{}{}", message.unwrap_or_else(|| lines.first().copied().unwrap_or("an error").to_owned()), at.unwrap_or_default())
}

/// A figure as text: its controls, handles, readout and error.
fn figure_text(name: &str, frame: &Frame, error: Option<String>) -> String {
    let mut out = format!("{name}:");
    if let Some(error) = error {
        out.push_str(&format!("\n- stopped with an error: {error}"));
    }
    for line in frame.controls.iter().filter_map(control_line) {
        out.push_str(&format!("\n- {line}"));
    }
    let handles = handles(frame);
    if !handles.is_empty() {
        let list: Vec<String> = handles
            .iter()
            .enumerate()
            .map(|(i, (_, at))| match at {
                Some((x, y)) => format!("{i} at ({x:.0}, {y:.0})"),
                None => format!("{i}"),
            })
            .collect();
        out.push_str(&format!("\n- drag handles (drawing {:.0} × {:.0}): {}", frame.width, frame.height, list.join(", ")));
    }
    if let Some(readout) = frame.readout.as_deref().map(plain).filter(|r| !r.is_empty()) {
        out.push_str(&format!("\n- readout: {}", short(&readout, 600)));
    }
    for line in covered_outlines(&frame.shapes) {
        out.push_str(&format!("\n- {line}"));
    }
    if frame.controls.is_empty() && handles.is_empty() && frame.error.is_none() {
        out.push_str(" not interactive");
    }
    out
}

/// A box's outline that boxes drawn after it partly paint over, as SVG
/// paints in order: a stroke straddles its edge, so a filled neighbour
/// drawn later hides the outer half on the sides they share, and a
/// highlighted cell in a grid shows a thick top and left but a thin right
/// and bottom. A later box whose own outline is at least as wide draws
/// the shared edge again, whole (an ordinary grid), so that's fine.
fn covered_outlines(shapes: &[Value]) -> Vec<String> {
    struct Box {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        stroke: Option<(String, f32)>,
        filled: bool,
    }
    fn style_num(s: &Value, keys: &[&str]) -> Option<f32> {
        keys.iter().find_map(|k| s.get(*k)).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).map(|n| n as f32)
    }
    fn paint(s: &Value, key: &str) -> Option<String> {
        s.get(key).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty() && *c != "none" && *c != "transparent").map(str::to_owned)
    }
    // Boxes in drawing order, through groups that only move or scale them.
    fn collect(shapes: &[Value], (dx, dy, k): (f32, f32, f32), out: &mut Vec<Box>) {
        for shape in shapes {
            let s = shape.get("s").cloned().unwrap_or(Value::Null);
            match shape.get("k").and_then(Value::as_str) {
                Some("group") => {
                    let tr = shape.get("transform");
                    if tr.and_then(|t| t.get("rotate")).and_then(Value::as_f64).is_some_and(|r| r % 360. != 0.) {
                        continue;
                    }
                    let (mut tx, mut ty) = (0., 0.);
                    if let Some([x, y]) = tr.and_then(|t| t.get("translate")).and_then(Value::as_array).map(|a| [a.first(), a.get(1)]) {
                        tx = x.and_then(Value::as_f64).unwrap_or(0.) as f32;
                        ty = y.and_then(Value::as_f64).unwrap_or(0.) as f32;
                    }
                    let scale = tr.and_then(|t| t.get("scale")).and_then(Value::as_f64).map_or(1., |n| n as f32);
                    let children = shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                    collect(children, (dx + tx * k, dy + ty * k, k * scale), out);
                }
                Some("rect") => {
                    let num = |key: &str| shape.get(key).and_then(Value::as_f64).unwrap_or(0.) as f32;
                    let (w, h) = (num("w").max(num("width")), num("h").max(num("height")));
                    let opacity = style_num(&s, &["opacity"]).unwrap_or(1.);
                    let width = style_num(&s, &["stroke-width", "strokeWidth", "width"]).unwrap_or(1.);
                    let dashed = s.get("stroke-dasharray").or_else(|| s.get("strokeDasharray")).is_some_and(|d| !d.is_null());
                    let stroke = paint(&s, "stroke").filter(|_| width > 0. && !dashed && opacity > 0.).map(|c| (c, width * k));
                    let filled = paint(&s, "fill").is_some() && opacity * style_num(&s, &["fill-opacity", "fillOpacity"]).unwrap_or(1.) >= 0.5;
                    out.push(Box { x: dx + num("x") * k, y: dy + num("y") * k, w: w * k, h: h * k, stroke, filled });
                }
                _ => {}
            }
        }
    }
    let mut boxes = Vec::new();
    collect(shapes, (0., 0., 1.), &mut boxes);
    if boxes.len() > 2000 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for (i, a) in boxes.iter().enumerate() {
        let Some((color, width)) = &a.stroke else { continue };
        let half = width / 2.;
        // The stroke's outer half on each side: (name, left, top, right, bottom).
        let bands = [
            ("top", a.x - half, a.y - half, a.x + a.w + half, a.y),
            ("right", a.x + a.w, a.y - half, a.x + a.w + half, a.y + a.h + half),
            ("bottom", a.x - half, a.y + a.h, a.x + a.w + half, a.y + a.h + half),
            ("left", a.x - half, a.y - half, a.x, a.y + a.h + half),
        ];
        let mut sides: Vec<&str> = Vec::new();
        for b in boxes[i + 1..].iter().filter(|b| b.filled) {
            if b.stroke.as_ref().is_some_and(|(_, w)| *w >= *width - 0.01) {
                continue;
            }
            // A box over the whole of this one hides it outright; that's a different matter.
            if b.x <= a.x && b.y <= a.y && b.x + b.w >= a.x + a.w && b.y + b.h >= a.y + a.h {
                continue;
            }
            for (side, l, t, r, bot) in bands {
                let (across, deep) = match side {
                    "top" | "bottom" => (r.min(b.x + b.w) - l.max(b.x), bot.min(b.y + b.h) - t.max(b.y)),
                    _ => (bot.min(b.y + b.h) - t.max(b.y), r.min(b.x + b.w) - l.max(b.x)),
                };
                if across > 4. && deep > 0.25 && !sides.contains(&side) {
                    sides.push(side);
                }
            }
        }
        if !sides.is_empty() {
            let order = ["top", "right", "bottom", "left"];
            sides.sort_by_key(|s| order.iter().position(|o| o == s));
            lines.push(format!(
                "outline covered: the rect at ({:.0}, {:.0}), {:.0} × {:.0}, stroke {color} {width}, has boxes drawn after it painting over its {} edge, so it looks thinner there than elsewhere. Shapes paint in order, as in SVG: draw it after the boxes it touches (a highlight in a second pass, after the grid).",
                a.x, a.y, a.w, a.h, sides.join(", ")
            ));
        }
    }
    if lines.len() > 4 {
        let more = lines.len() - 3;
        lines.truncate(3);
        lines.push(format!("{more} more outlines are covered the same way."));
    }
    lines
}

/// Where the view is, the outline with what's in view, the figures that
/// act or stopped, and the page's problems.
fn page_text(p: &LearnPane, path: &str, width: f32) -> String {
    let Some(state) = p.explainer.as_ref() else { return format!("{path} isn't open.") };
    let Some(loaded) = state.loaded.as_ref() else { return format!("{path} is still being read.") };
    let view = f32::from(state.scroll.bounds().size.height);
    let top = f32::from(state.scroll.bounds().top());
    let max = f32::from(state.scroll.max_offset().y).max(0.);
    // `+ 0.` turns -0 into 0.
    let scrolled = f32::from(-state.scroll.offset().y).clamp(0., max) + 0.;
    let mut out = format!(
        "{path}, drawn by Learn in a {width:.0}-point-wide pane, as the learner sees it. In view: {:.0}–{:.0} of {:.0} pt{}.",
        scrolled,
        scrolled + view,
        max + view,
        if max <= 0.5 { " (the whole page)" } else if scrolled <= 0.5 { " (the top)" } else if scrolled >= max - 0.5 { " (the end)" } else { "" }
    );
    // The outline, marking what's in view.
    if let Some(outline) = &state.reader.outline {
        let marks = outline.marks.borrow();
        let lines: Vec<String> = outline
            .outline
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.level <= 2)
            .map(|(i, e)| {
                let at = marks.get(i).copied().flatten().map(|y| f32::from(y) - top);
                let place = match at {
                    Some(y) if y < 0. => "above",
                    Some(y) if y <= view => "in view",
                    Some(_) => "below",
                    None => "not drawn",
                };
                let number = e.number.map(|n| format!("{n} ")).unwrap_or_else(|| if e.level == 2 { "  ".into() } else { String::new() });
                format!("- {number}{} ({place})", short(&e.title, 80))
            })
            .collect();
        if !lines.is_empty() {
            out.push_str(&format!("\nOutline (`at` takes a section's number or title):\n{}", lines.join("\n")));
        }
    }
    // Figures that act, and any that stopped.
    let cards = state.live.cards.borrow();
    let mut figures = Vec::new();
    for (place, mounted) in loaded.figures.iter().enumerate() {
        let name = figure_name(&loaded.doc, place);
        let index = loaded.doc.figures.get(place).map(|s| s.figure);
        let where_ = index.and_then(|i| cards.get(&i)).map(|b| {
            let (t, bottom) = (f32::from(b.top()) - top, f32::from(b.bottom()) - top);
            if bottom < 0. { "above" } else if t > view { "below" } else { "in view" }
        });
        let where_ = where_.map(|w| format!(" ({w})")).unwrap_or_default();
        match mounted {
            Mounted::Failed(error) => figures.push(format!("- {name}{where_}: its program failed: {}", stopped(loaded, place, error))),
            Mounted::Frame(frame) => {
                let shown = state.frame_for(place).unwrap_or(frame);
                if let Some(error) = &shown.error {
                    figures.push(format!("- {name}{where_}: stopped with an error: {}", stopped(loaded, place, error)));
                } else if !shown.controls.is_empty() || !handles(shown).is_empty() {
                    let controls: Vec<String> = shown.controls.iter().filter_map(control_line).collect();
                    let n = handles(shown).len();
                    let mut parts = controls;
                    if n > 0 {
                        parts.push(format!("{n} drag handle{}", if n == 1 { "" } else { "s" }));
                    }
                    figures.push(format!("- {name}{where_}: {}", parts.join("; ")));
                } else {
                    figures.push(format!("- {name}{where_}"));
                }
            }
        }
    }
    if !figures.is_empty() {
        out.push_str(&format!("\nFigure programs (explainer_figure acts on them):\n{}", figures.join("\n")));
    }
    if !loaded.problems.is_empty() {
        out.push_str(&format!("\nThe page lists these problems at its top ({}): what the format doesn't have, and what its scripts raised:\n{}", loaded.problems.len(), loaded.problems.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n")));
    }
    out
}

/// A visual's figures as agents see them (`html_preview`): each program's
/// controls and handles, or the error it stopped with; and the page's
/// problems (what the format doesn't have, what the scripts raised).
pub fn visual_report(p: &LearnPane) -> Option<(Vec<String>, Vec<String>)> {
    let state = p.explainer.as_ref()?;
    let loaded = state.loaded.as_ref()?;
    let mut figures = Vec::new();
    for (place, mounted) in loaded.figures.iter().enumerate() {
        let name = figure_name(&loaded.doc, place);
        match mounted {
            Mounted::Failed(error) => figures.push(format!("{name}: its program failed: {}", stopped(loaded, place, error))),
            Mounted::Frame(frame) => {
                let shown = state.frame_for(place).unwrap_or(frame);
                let error = shown.error.as_ref().map(|e| stopped(loaded, place, e));
                figures.push(figure_text(&name, shown, error));
            }
        }
    }
    Some((figures, loaded.problems.clone()))
}

impl super::ExplainerPage {
    /// The frame a figure shows now.
    fn frame_for(&self, place: usize) -> Option<&Frame> {
        match self.loaded.as_ref()?.figures.get(place)? {
            Mounted::Frame(frame) => Some(frame),
            Mounted::Failed(_) => None,
        }
    }
}

// ---- scrolling ----

enum Target {
    Top,
    Bottom,
    Down,
    Up,
    /// A content y (from the page's top).
    At(f32),
}

/// Where `at` points: top, bottom, down, up, a section's number or
/// title, a figure ("Figure 3", "#id") or an element's id.
fn target(p: &LearnPane, at: &str) -> Result<Target, String> {
    let state = p.explainer.as_ref().ok_or("The page isn't open.")?;
    let loaded = state.loaded.as_ref().ok_or("The page is still being read.")?;
    let at = at.trim();
    let lower = at.to_lowercase();
    match lower.as_str() {
        "top" | "start" => return Ok(Target::Top),
        "bottom" | "end" => return Ok(Target::Bottom),
        "down" | "next" => return Ok(Target::Down),
        "up" | "previous" => return Ok(Target::Up),
        _ => {}
    }
    let top = f32::from(state.scroll.bounds().top());
    let scrolled = f32::from(-state.scroll.offset().y);
    let content = |window_y: Pixels| f32::from(window_y) - top + scrolled;
    // A figure, by its number or id.
    let figure_like = lower.starts_with("figure") || at.starts_with('#');
    if figure_like {
        if let Ok(place) = find_figure(&loaded.doc, at) {
            let index = loaded.doc.figures[place].figure;
            if let Some(b) = state.live.cards.borrow().get(&index) {
                return Ok(Target::At(content(b.top())));
            }
        }
        // A figure that isn't a program (a table, a listing, a picture): by number.
        if let Some(n) = lower.trim_start_matches("figure").trim().parse::<usize>().ok() {
            let mut index = None;
            loaded.doc.visit(&mut |b| {
                if let Block::Figure(f) = b
                    && f.number == Some(n)
                {
                    index = Some(f.index);
                }
            });
            if let Some(b) = index.and_then(|i| state.live.cards.borrow().get(&i).copied()) {
                return Ok(Target::At(content(b.top())));
            }
        }
    }
    if let Some(y) = state.anchors.borrow().get(at.trim_start_matches('#')) {
        return Ok(Target::At(content(*y)));
    }
    // A section or heading: its number, else its title.
    if let Some(outline) = &state.reader.outline {
        let marks = outline.marks.borrow();
        let entries = &outline.outline.entries;
        let number = lower.trim_start_matches("section").trim().parse::<usize>().ok();
        let found = entries
            .iter()
            .position(|e| number.is_some() && e.number == number && e.level == 1)
            .or_else(|| entries.iter().position(|e| e.title.to_lowercase() == lower))
            .or_else(|| entries.iter().position(|e| e.title.to_lowercase().contains(&lower)));
        if let Some(y) = found.and_then(|i| marks.get(i).copied().flatten()) {
            return Ok(Target::At(content(y)));
        }
    }
    Err(format!("Nothing on the page is “{at}”: give top, bottom, down, up, a section's number or title, a figure (\"Figure 3\", \"#id\") or an element's id."))
}

fn scroll(p: &mut LearnPane, target: Target, cx: &mut Context<LearnPane>) {
    let Some(state) = p.explainer.as_ref() else { return };
    state.reader.anchor.set(None);
    let view = f32::from(state.scroll.bounds().size.height);
    let max = f32::from(state.scroll.max_offset().y).max(0.);
    let now = f32::from(-state.scroll.offset().y);
    let y = match target {
        Target::Top => 0.,
        Target::Bottom => max,
        Target::Down => now + view * 0.85,
        Target::Up => now - view * 0.85,
        Target::At(y) => y - 16.,
    };
    state.scroll.set_offset(point(px(0.), px(-y.clamp(0., max))));
    cx.notify();
}

// ---- the tools ----

/// `view_explainer`: a picture of the explainer as Learn draws it.
pub fn view(call: Call, path: Task<Result<String, String>>, cx: &mut App) -> Task<ToolResult> {
    let key = call.chat.clone().unwrap_or_default();
    let vault = call.vault.clone();
    let at = call.args.text("at");
    let width = call.args.get("width").and_then(Value::as_f64).map(|w| (w as f32).clamp(480., 1600.));
    let fresh = call.args.flag("fresh");
    let folder = match crate::app_tools::browser::picture::folder(&call, cx) {
        Ok(folder) => folder,
        Err(error) => return Task::ready(ToolResult::failed(error)),
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let path = match path.await {
            Ok(path) => path,
            Err(error) => return ToolResult::failed(error),
        };
        let (window, pane) = match ready(&key, &vault, &path, width, fresh, cx).await {
            Ok(view) => view,
            Err(error) => return ToolResult::failed(error),
        };
        if let Some(at) = at {
            match look(&pane, cx, |p| target(p, &at)) {
                Ok(t) => act(&pane, cx, |p, cx| scroll(p, t, cx)),
                Err(error) => return ToolResult::failed(error),
            }
            settle(window, &pane, 250, cx).await;
        } else {
            settle(window, &pane, 60, cx).await;
        }
        let width = cx.update(|cx| cx.default_global::<Views>().0.get(&key).map_or(WIDTH, |v| v.width));
        let text = look(&pane, cx, |p| page_text(p, &path, width));
        match picture(window, None, cx) {
            Ok((png, w, h)) => with_picture(format!("{text}\nThe picture: the pane as drawn now, {w} × {h} px."), png, folder, &path),
            Err(error) => ToolResult::failed(error),
        }
    })
}

/// `explainer_figure`: acts on one figure as the learner would, through
/// Learn's figure engine, and shows the figure after.
pub fn figure(call: Call, path: Task<Result<String, String>>, cx: &mut App) -> Task<ToolResult> {
    let key = call.chat.clone().unwrap_or_default();
    let vault = call.vault.clone();
    let args = call.args.clone();
    let folder = match crate::app_tools::browser::picture::folder(&call, cx) {
        Ok(folder) => folder,
        Err(error) => return Task::ready(ToolResult::failed(error)),
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let fail = ToolResult::failed;
        let path = match path.await {
            Ok(path) => path,
            Err(error) => return fail(error),
        };
        let Some(name) = args.text("figure") else { return fail("Give `figure`: its number (\"Figure 3\") or id (\"#chain\").".into()) };
        let (window, pane) = match ready(&key, &vault, &path, None, args.flag("fresh"), cx).await {
            Ok(view) => view,
            Err(error) => return fail(error),
        };
        let place = match look(&pane, cx, |p| p.explainer.as_ref().and_then(|e| e.loaded.as_ref()).map(|l| find_figure(&l.doc, &name))) {
            Some(Ok(place)) => place,
            Some(Err(error)) => return fail(error),
            None => return fail("The page isn't open.".into()),
        };
        let action = args.text("action").unwrap_or_else(|| "look".into());
        let done = match perform(&pane, window, place, &action, &args, cx).await {
            Ok(done) => done,
            Err(error) => return fail(error),
        };
        // The figure in view, then pictured alone.
        let index = look(&pane, cx, |p| p.explainer.as_ref().and_then(|e| e.loaded.as_ref()).and_then(|l| l.doc.figures.get(place)).map(|s| s.figure));
        let in_view = look(&pane, cx, |p| {
            let state = p.explainer.as_ref()?;
            let card = *state.live.cards.borrow().get(&index?)?;
            let frame = state.scroll.bounds();
            Some(card.top() >= frame.top() && card.bottom() <= frame.bottom())
        });
        if in_view != Some(true) {
            let t = look(&pane, cx, |p| {
                let state = p.explainer.as_ref()?;
                let card = *state.live.cards.borrow().get(&index?)?;
                let top = f32::from(state.scroll.bounds().top());
                let scrolled = f32::from(-state.scroll.offset().y);
                Some(Target::At(f32::from(card.top()) - top + scrolled))
            });
            if let Some(t) = t {
                act(&pane, cx, |p, cx| scroll(p, t, cx));
            }
        }
        settle(window, &pane, 200, cx).await;
        let (text, card, clip) = look(&pane, cx, |p| {
            let state = p.explainer.as_ref();
            let loaded = state.and_then(|e| e.loaded.as_ref());
            let label = loaded.map(|l| figure_name(&l.doc, place)).unwrap_or_default();
            let text = match (state.and_then(|s| s.frame_for(place)), loaded) {
                (Some(frame), Some(loaded)) => figure_text(&label, frame, frame.error.as_deref().map(|e| stopped(loaded, place, e))),
                (_, Some(loaded)) => format!("{label}: its program failed: {}", loaded.figures.get(place).and_then(Mounted::error).map(|e| stopped(loaded, place, e)).unwrap_or_default()),
                _ => format!("{label}: the page isn't open."),
            };
            let card = state.and_then(|s| index.and_then(|i| s.live.cards.borrow().get(&i).copied()));
            (text, card, state.map(|s| s.scroll.bounds()))
        });
        let crop = match (card, clip) {
            (Some(card), Some(clip)) => Some(card.intersect(&clip)).filter(|b| b.size.width > px(1.) && b.size.height > px(1.)),
            _ => None,
        };
        let note = if crop.is_some_and(|c| card.is_some_and(|card| c.size.height + px(1.) < card.size.height)) { " (taller than the view: its top part)" } else { "" };
        match picture(window, crop, cx) {
            Ok((png, w, h)) => with_picture(format!("{done}\n{text}\nThe picture: the figure as drawn now{note}, {w} × {h} px."), png, folder, &format!("{path} {name}")),
            Err(error) => fail(error),
        }
    })
}

/// The control a name means: its id, or its label (any case).
fn find_control<'a>(frame: &'a Frame, name: &str) -> Result<&'a Control, String> {
    let lower = name.trim().to_lowercase();
    frame
        .controls
        .iter()
        .find(|c| control_id(c) == Some(name.trim()))
        .or_else(|| frame.controls.iter().find(|c| control_label(c).to_lowercase() == lower))
        .or_else(|| frame.controls.iter().find(|c| !lower.is_empty() && control_label(c).to_lowercase().contains(&lower)))
        .ok_or_else(|| {
            let known: Vec<String> = frame.controls.iter().filter_map(control_line).collect();
            format!("This figure has no control “{name}”. Its controls: {}.", if known.is_empty() { "none".into() } else { known.join("; ") })
        })
}

async fn perform(pane: &Entity<LearnPane>, window: AnyWindowHandle, place: usize, action: &str, args: &crate::app_tools::Args, cx: &mut AsyncApp) -> Result<String, String> {
    let frame = look(pane, cx, |p| p.explainer.as_ref().and_then(|e| e.frame_for(place)).cloned()).ok_or("This figure's program failed, so it can't be acted on.")?;
    if frame.error.is_some() && action != "look" {
        return Err("This figure stopped with an error, so it can't be acted on (look shows the error).".into());
    }
    let send = |pane: &Entity<LearnPane>, event: Value, cx: &mut AsyncApp| act(pane, cx, |p, cx| p.explainer_event(place, event, cx));
    let control = || args.text("control").ok_or_else(|| "Give `control`: its id or label.".to_owned());
    let done = match action {
        "look" => "Looked.".to_owned(),
        "click" | "next" | "back" => {
            let name = if action == "click" { control()? } else { args.text("control").unwrap_or_default() };
            // A stepper's next and back: "next", "back", or "<stepper> next".
            let stepper = |word: &str| -> Option<String> {
                let steppers: Vec<&str> = frame.controls.iter().filter_map(|c| if let Control::Stepper { id, .. } = c { Some(id.as_str()) } else { None }).collect();
                let named = name.trim().trim_end_matches(word).trim_end_matches(':').trim();
                let id = if named.is_empty() || named == word { steppers.first().copied() } else { steppers.iter().copied().find(|s| *s == named) };
                id.map(|id| format!("{id}:{word}"))
            };
            let lower = name.trim().to_lowercase();
            let word = if action != "click" { Some(action) } else if lower.ends_with("next") { Some("next") } else if lower.ends_with("back") { Some("back") } else { None };
            match word.and_then(|w| stepper(w).map(|c| (w, c))).filter(|_| find_control(&frame, &name).map_or(true, |c| matches!(c, Control::Stepper { .. }))) {
                Some((w, control)) => {
                    send(pane, json!({ "k": "click", "control": control }), cx);
                    format!("Clicked the stepper's {w}.")
                }
                None => {
                    let c = find_control(&frame, &name)?;
                    match c {
                        Control::Button { id, disabled, label, .. } => {
                            if *disabled {
                                return Err(format!("The button “{}” is disabled.", plain(label)));
                            }
                            send(pane, json!({ "k": "click", "control": id }), cx);
                            format!("Clicked “{}”.", plain(label))
                        }
                        Control::Play { id, label, .. } => {
                            send(pane, json!({ "k": "click", "control": id }), cx);
                            format!("Clicked “{}” (wait lets an animation run).", plain(label))
                        }
                        Control::Toggle { id, value, label } => {
                            send(pane, json!({ "k": "input", "control": id, "value": !value }), cx);
                            format!("Turned “{}” {}.", plain(label), if *value { "off" } else { "on" })
                        }
                        Control::Stepper { id, .. } => {
                            send(pane, json!({ "k": "click", "control": format!("{id}:next") }), cx);
                            "Clicked the stepper's next.".to_owned()
                        }
                        _ => return Err("That control isn't clicked: use choose for a choice, set for a slider, toggle or text field.".into()),
                    }
                }
            }
        }
        "choose" => {
            let c = find_control(&frame, &control()?)?;
            let Control::Choice { id, options, .. } = c else { return Err("choose is for a choice; this control isn't one.".into()) };
            let wanted = args.get("value").cloned().ok_or("Give `value`: the option's label or value.")?;
            let wanted_text = wanted.as_str().map(|s| s.trim().to_lowercase()).unwrap_or_else(|| wanted.to_string());
            let (n, (value, label)) = options
                .iter()
                .enumerate()
                .find(|(_, (v, l))| *v == wanted || plain(l).to_lowercase() == wanted_text || v.as_str().is_some_and(|s| s.to_lowercase() == wanted_text) || v.to_string() == wanted_text)
                .ok_or_else(|| format!("The choice has no option {wanted}. Its options: {}.", options.iter().map(|(_, l)| plain(l)).collect::<Vec<_>>().join(", ")))?;
            send(pane, json!({ "k": "choose", "control": id, "value": value, "option": n }), cx);
            format!("Chose “{}”.", plain(label))
        }
        "set" => {
            let c = find_control(&frame, &control()?)?;
            let value = args.get("value").cloned().ok_or("Give `value`.")?;
            match c {
                Control::Slider { id, min, max, .. } => {
                    let v = value.as_f64().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok())).ok_or("A slider's value is a number.")?;
                    let (lo, hi) = (min.as_f64().unwrap_or(f64::MIN), max.as_f64().unwrap_or(f64::MAX));
                    let v = v.clamp(lo.min(hi), hi.max(lo));
                    send(pane, json!({ "k": "input", "control": id, "value": v }), cx);
                    format!("Set the slider to {v}.")
                }
                Control::Toggle { id, .. } => {
                    let v = value.as_bool().or_else(|| value.as_str().map(|s| matches!(s.trim(), "on" | "true" | "yes"))).ok_or("A toggle's value is true or false.")?;
                    send(pane, json!({ "k": "input", "control": id, "value": v }), cx);
                    format!("Turned it {}.", if v { "on" } else { "off" })
                }
                Control::Input { id, .. } => {
                    let v = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
                    // The field shows the engine's value once drawn (`ensure_explainer_inputs`).
                    send(pane, json!({ "k": "input", "control": id, "value": v }), cx);
                    format!("Typed {v:?}.")
                }
                _ => return Err("set is for a slider, toggle or text field.".into()),
            }
        }
        "drag" => {
            let list = handles(&frame);
            if list.is_empty() {
                return Err("This figure has nothing to drag.".into());
            }
            let n = args.get("handle").and_then(Value::as_u64).unwrap_or(0) as usize;
            let (handle, from) = list.get(n).cloned().ok_or_else(|| format!("The figure has handles 0 to {}.", list.len() - 1))?;
            let to = args.get("to").and_then(Value::as_array).and_then(|a| Some((a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))).ok_or("Give `to`: [x, y] in the drawing's coordinates.")?;
            let from = from.unwrap_or(to);
            act(pane, cx, |p, cx| p.explainer_grab(place, handle.clone(), cx));
            // Through the way, as a pointer moves.
            for i in 1..=8 {
                let t = i as f32 / 8.;
                let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                act(pane, cx, |p, cx| p.explainer_drag(x, y, cx));
                draw(window, pane, cx);
                wait(16, cx).await;
            }
            act(pane, cx, |p, cx| p.explainer_release(cx));
            format!("Dragged handle {n} from ({:.0}, {:.0}) to ({:.0}, {:.0}).", from.0, from.1, to.0, to.1)
        }
        "wait" => {
            let ms = args.get("ms").and_then(Value::as_u64).unwrap_or(1000).min(15_000);
            // Timers run on their own; animation is ticked by each drawing.
            settle(window, pane, ms, cx).await;
            format!("Waited {ms} ms.")
        }
        other => return Err(format!("No action {other}: look, click, next, back, choose, set, drag or wait.")),
    };
    settle(window, pane, 120, cx).await;
    Ok(done)
}

/// Verification runs: the chat's view's window (`""`: calls with no chat).
pub fn window_for_test(key: &str, cx: &mut App) -> Option<AnyWindowHandle> {
    cx.default_global::<Views>().0.get(key).map(|v| v.window)
}

// ---- html_preview: a chat visual, drawn as its row will draw it ----

/// The window's root for a visual's preview: the chat's background under
/// the visual, at the reply column's width.
struct VisualFrame {
    pane: Entity<LearnPane>,
    width: f32,
}

impl Render for VisualFrame {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        div().size_full().bg(c.background).child(div().w(px(self.width)).child(self.pane.clone()))
    }
}

/// What `html_preview` reports of a visual: drawn, as the chat's row draws
/// it, in a window never shown, at `width` points.
pub struct VisualPreview {
    pub png: Vec<u8>,
    pub height: f32,
    pub figures: Vec<String>,
    pub problems: Vec<String>,
}

/// Draws the page at `path` (absolute) as a chat visual and pictures it.
pub async fn preview_visual(path: &str, width: f32, text_size: f32, cx: &mut AsyncApp) -> Result<VisualPreview, String> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(-30000.), px(-30000.)), size(px(width), px(4000.))))),
        focus: false,
        show: false,
        titlebar: None,
        ..Default::default()
    };
    let path_owned = path.to_owned();
    let mut made: Option<Entity<LearnPane>> = None;
    let opened = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            let pane = cx.new(|cx| LearnPane::inline_visual(path_owned, text_size, cx));
            made = Some(pane.clone());
            cx.new(|_| VisualFrame { pane, width })
        })
    });
    let (window, _frame) = opened.map_err(|e| format!("The visual couldn't be drawn: {e}"))?;
    cx.update(|cx| mark_hidden(window, cx));
    let pane = made.ok_or("The visual couldn't be drawn.")?;
    let result = async {
        let start = Instant::now();
        loop {
            draw(window, &pane, cx);
            let (loaded, error) = look(&pane, cx, |p| p.explainer.as_ref().map_or((false, None), |e| (e.loaded.is_some(), e.error.clone())));
            if let Some(error) = error {
                return Err(error);
            }
            if loaded {
                break;
            }
            if start.elapsed() > LOAD {
                return Err(format!("The visual took over {} s to read and run.", LOAD.as_secs()));
            }
            wait(30, cx).await;
        }
        settle(window, &pane, 400, cx).await;
        let height = look(&pane, cx, |p| p.inline_height()).max(1.);
        let crop = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height.min(4000.))));
        let (png, _, _) = picture(window, Some(crop), cx)?;
        let (figures, problems) = look(&pane, cx, |p| visual_report(p)).unwrap_or_default();
        Ok(VisualPreview { png, height, figures, problems })
    }
    .await;
    let _ = window.update(cx, |_, window, _| window.remove_window());
    result
}

#[cfg(test)]
mod tests {
    use super::covered_outlines;
    use serde_json::{Value, json};

    fn cell(x: f32, y: f32, stroke: &str, width: f32) -> Value {
        json!({ "k": "rect", "x": x, "y": y, "w": 58., "h": 58., "s": { "fill": "raised", "stroke": stroke, "stroke-width": width } })
    }

    /// A 3 × 3 grid, its cell (1, 0) outlined red and 3 wide, drawn `hot_last` or in the loop.
    fn grid(hot_last: bool) -> Vec<Value> {
        let mut shapes = Vec::new();
        for r in 0..3 {
            for k in 0..3 {
                let hot = r == 1 && k == 0;
                if !(hot && hot_last) {
                    shapes.push(cell(430. + k as f32 * 58., 50. + r as f32 * 58., if hot { "red" } else { "edge" }, if hot { 3. } else { 1.5 }));
                }
            }
        }
        if hot_last {
            shapes.push(cell(430., 108., "red", 3.));
        }
        shapes
    }

    #[test]
    fn a_highlight_drawn_mid_grid_is_reported_on_the_sides_its_neighbours_cover() {
        let lines = covered_outlines(&grid(false));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("(430, 108)") && lines[0].contains("right, bottom edge"), "{}", lines[0]);
    }

    #[test]
    fn a_plain_grid_and_a_highlight_drawn_last_are_fine() {
        assert!(covered_outlines(&grid(true)).is_empty());
        let plain: Vec<Value> = (0..9).map(|i| cell(430. + (i % 3) as f32 * 58., 50. + (i / 3) as f32 * 58., "edge", 1.5)).collect();
        assert!(covered_outlines(&plain).is_empty());
    }

    #[test]
    fn groups_move_the_boxes_they_hold() {
        let shapes = vec![json!({ "k": "group", "transform": { "translate": [100., 0.] }, "children": [cell(0., 0., "red", 3.), cell(58., 0., "edge", 1.5)] })];
        let lines = covered_outlines(&shapes);
        assert!(lines.len() == 1 && lines[0].contains("(100, 0)") && lines[0].contains("right edge"), "{lines:?}");
    }
}
