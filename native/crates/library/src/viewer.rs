//! The detail view's model (`src/library/Viewer.tsx`), after Eagle's: smart
//! zoom on opening, the wheel's zoom steps, the zoom ladder and presets,
//! panning kept within the picture, easing, stepping through the order
//! without wrapping, the minimap, and each item's zoom remembered for the
//! session. The app draws the picture at `view` and feeds input here.
//!
//! Coordinates: the view's `x`, `y` offset the picture's centre from the
//! stage's centre, in screen points; `zoom` is screen points per image pixel.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// `ladder`: + and − step through these.
pub const LADDER: [f64; 8] = [0.05, 0.1, 0.25, 0.5, 1., 2., 4., 8.];
/// The zoom menu's presets.
pub const PRESETS: [f64; 11] = [0.05, 0.1, 0.25, 0.5, 1., 1.25, 1.5, 2., 3., 4., 8.];
pub const MAX_ZOOM: f64 = 8.;
pub const MIN_ZOOM: f64 = 0.05;
/// Playback speeds ⇧. and ⇧, step through.
pub const SPEEDS: [f64; 11] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 3., 4., 8.];
/// Each frame moves this share of the way to the target.
pub const EASE: f64 = 0.32;

/// What the wheel does over an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollAction {
    Zoom,
    Pan,
    Paging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoScroll {
    Progress,
    Volume,
}

/// Viewer settings, with the Electron app's
/// `localStorage['notolibra-library-viewer']` keys; the defaults are
/// Macklin's Eagle preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewerPreferences {
    pub scroll: ScrollAction,
    pub video_scroll: VideoScroll,
    pub remember_zoom: bool,
    pub auto_play: bool,
    pub loop_short: bool,
    pub remember_position: bool,
    pub navigator: bool,
}

impl Default for ViewerPreferences {
    fn default() -> Self {
        ViewerPreferences {
            scroll: ScrollAction::Zoom,
            video_scroll: VideoScroll::Progress,
            remember_zoom: true,
            auto_play: true,
            loop_short: true,
            remember_position: true,
            navigator: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1., x: 0., y: 0. }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    /// Eagle's smart zoom.
    Smart,
    /// Fit to the window, enlarging small images (backtick).
    Window,
}

fn density(name: &str) -> Option<f64> {
    // `/@(\d(?:\.\d)?)x$/i`
    let lower = name.to_ascii_lowercase();
    let body = lower.strip_suffix('x')?;
    let at = body.rfind('@')?;
    let digits = &body[at + 1..];
    let b = digits.as_bytes();
    let ok = match b.len() {
        1 => b[0].is_ascii_digit(),
        3 => b[0].is_ascii_digit() && b[1] == b'.' && b[2].is_ascii_digit(),
        _ => false,
    };
    ok.then(|| digits.parse().ok()).flatten()
}

/// `smartView`: fit large images, show small ones at 100%; tall screenshots
/// fit to width from the top; `@2x`-style names at their logical size.
pub fn smart_view(name: &str, w: f64, h: f64, stage_w: f64, stage_h: f64, mode: FitMode) -> View {
    let fit = (stage_w / w).min(stage_h / h);
    if mode == FitMode::Window {
        return View { zoom: MAX_ZOOM.min(fit), x: 0., y: 0. };
    }
    if let Some(density) = density(name) {
        return View { zoom: (1. / density).min(fit), x: 0., y: 0. };
    }
    if (w >= 960. && h > 1.8 * w) || (w >= 320. && h > 2.7 * w) {
        let zoom = 1f64.min(stage_w / w);
        return View { zoom, x: 0., y: (h * zoom - stage_h) / 2. };
    }
    View { zoom: 1f64.min(fit), x: 0., y: 0. }
}

/// `clampView`: the picture covers the stage on axes where it is larger, and
/// is centred where it is smaller.
pub fn clamp_view(view: View, w: f64, h: f64, stage_w: f64, stage_h: f64) -> View {
    let axis =
        |offset: f64, size: f64, stage: f64| if size <= stage { 0. } else { offset.min((size - stage) / 2.).max(-(size - stage) / 2.) };
    View { zoom: view.zoom, x: axis(view.x, w * view.zoom, stage_w), y: axis(view.y, h * view.zoom, stage_h) }
}

/// One frame of easing toward `goal`; the second value says it arrived.
pub fn ease(current: View, goal: View) -> (View, bool) {
    let next = View {
        zoom: current.zoom + (goal.zoom - current.zoom) * EASE,
        x: current.x + (goal.x - current.x) * EASE,
        y: current.y + (goal.y - current.y) * EASE,
    };
    let done = (next.zoom - goal.zoom).abs() < goal.zoom * 0.002 && (next.x - goal.x).abs() < 0.5 && (next.y - goal.y).abs() < 0.5;
    if done { (goal, true) } else { (next, false) }
}

/// `zoomAt`: zoom to `zoom` keeping a stage point (from the stage's centre)
/// fixed. The result still needs [`clamp_view`].
pub fn zoom_at(from: View, zoom: f64, px: f64, py: f64) -> View {
    let next = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    let k = next / from.zoom;
    View { zoom: next, x: px - (px - from.x) * k, y: py - (py - from.y) * k }
}

/// `ladderStep`: the next ladder zoom up or down, if there is one.
pub fn ladder_step(current: f64, up: bool) -> Option<f64> {
    if up { LADDER.iter().copied().find(|v| *v > current * 1.001) } else { LADDER.iter().rev().copied().find(|v| *v < current * 0.999) }
}

/// A wheel event over an image as the zoom needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelInput {
    /// A wheel or trackpad scroll: `legacy` is the old `wheelDelta` (120 a
    /// notch, up positive). Without one, use [`legacy_delta`].
    Scroll { legacy: f64 },
    /// A trackpad pinch: Chrome's ctrl-wheel `deltaY`. From a native
    /// magnification `m` (0.1 = 10%), pass `-100 · m`.
    Pinch { delta_y: f64 },
}

/// The legacy delta Eagle reads, from `deltaY` (lines when `lines`).
pub fn legacy_delta(delta_y: f64, lines: bool) -> f64 {
    -delta_y * if lines { 40. } else { 1.2 }
}

/// The wheel's zoom target (Eagle's step): up to 20% a notch, less for
/// smaller deltas, tiny ones ignored; it never zooms out past `fit_zoom` and
/// stops at 800%. `None` when the event doesn't zoom.
pub fn wheel_zoom(current: f64, fit_zoom: f64, input: WheelInput) -> Option<f64> {
    let delta = match input {
        WheelInput::Pinch { delta_y } => -delta_y / 10.,
        WheelInput::Scroll { legacy } => {
            if legacy.abs() < 1. {
                return None;
            }
            legacy / 100.
        }
    };
    if delta == 0. {
        return None;
    }
    Some(if delta > 0. {
        MAX_ZOOM.min(current * if delta < 1. { 1. + 0.2 * delta } else { 1.2 })
    } else {
        current.min(fit_zoom).max(current / if delta > -1. { 1. + 0.2 * -delta } else { 1.2 })
    })
}

/// The wheel in pan mode (delta ÷ 1.2).
pub fn wheel_pan(view: View, delta_x: f64, delta_y: f64) -> View {
    View { zoom: view.zoom, x: view.x - delta_x / 1.2, y: view.y - delta_y / 1.2 }
}

/// The fitted zoom (`fitZoom`): never above 100%.
pub fn fit_zoom(w: f64, h: f64, stage_w: f64, stage_h: f64) -> f64 {
    1f64.min(stage_w / w).min(stage_h / h)
}

/// Whether the picture is larger than the stage (then dragging pans and the
/// navigator shows).
pub fn larger(view: View, w: f64, h: f64, stage_w: f64, stage_h: f64) -> bool {
    w * view.zoom > stage_w + 1. || h * view.zoom > stage_h + 1.
}

/// The navigator minimap: its size and the visible part's rectangle
/// (x, y, w, h) inside it.
pub fn navigator(view: View, w: f64, h: f64, stage_w: f64, stage_h: f64) -> ((f64, f64), (f64, f64, f64, f64)) {
    let scale = (160. / w).min(120. / h);
    let (mw, mh) = (w * scale, h * scale);
    let shown_w = 1f64.min(stage_w / (w * view.zoom));
    let shown_h = 1f64.min(stage_h / (h * view.zoom));
    let cx = 0.5 - view.x / (w * view.zoom);
    let cy = 0.5 - view.y / (h * view.zoom);
    ((mw, mh), ((cx - shown_w / 2.) * mw, (cy - shown_h / 2.) * mh, shown_w * mw, shown_h * mh))
}

/// Dragging in the navigator at fraction (fx, fy) of it: the pan offset.
pub fn navigator_pan(fx: f64, fy: f64, w: f64, h: f64, zoom: f64) -> (f64, f64) {
    ((0.5 - fx) * w * zoom, (0.5 - fy) * h * zoom)
}

/// `step(by)` through the current order, without wrapping.
pub fn step<'a>(order: &'a [String], current: &str, by: i64) -> Result<&'a str, &'static str> {
    let index = order.iter().position(|id| id == current).map_or(-1, |i| i as i64);
    let next = index + by;
    if next < 0 || next >= order.len() as i64 {
        return Err(if by > 0 { "Last item" } else { "First item" });
    }
    Ok(&order[next as usize])
}

/// The seek step for a video's wheel (`seekStep`): 2% of the length, at most
/// 10 s, scaled by the scroll.
pub fn seek_step(duration: f64, delta: f64) -> f64 {
    if duration.is_nan() || duration <= 0. {
        return 0.;
    }
    (duration * 0.02).min(10.) * (0.1 + (delta.abs() / 100.).min(1.) * 0.9)
}

/// The next playback speed up or down from `current`.
pub fn next_speed(current: f64, up: bool) -> f64 {
    let at = SPEEDS.iter().position(|s| *s == current).map_or(3, |i| i as i64);
    SPEEDS[(at + if up { 1 } else { -1 }).clamp(0, SPEEDS.len() as i64 - 1) as usize]
}

/// The session's memory: each item's view (when remembered), video
/// positions, and the fit mode last chosen.
#[derive(Clone, Debug)]
pub struct ViewerSession {
    pub remembered: HashMap<String, View>,
    pub positions: HashMap<String, f64>,
    pub last_mode: FitMode,
}

impl Default for ViewerSession {
    fn default() -> Self {
        ViewerSession { remembered: HashMap::new(), positions: HashMap::new(), last_mode: FitMode::Smart }
    }
}

impl ViewerSession {
    /// The view an item opens with: its remembered view, else smart zoom (or
    /// fit to window if that mode is on), clamped.
    #[allow(clippy::too_many_arguments)]
    pub fn opening_view(&self, prefs: &ViewerPreferences, id: &str, name: &str, w: f64, h: f64, stage_w: f64, stage_h: f64) -> View {
        let saved = (prefs.remember_zoom && self.last_mode == FitMode::Smart).then(|| self.remembered.get(id).copied()).flatten();
        clamp_view(saved.unwrap_or_else(|| smart_view(name, w, h, stage_w, stage_h, self.last_mode)), w, h, stage_w, stage_h)
    }

    /// `go(next)`: the new target, clamped and remembered.
    #[allow(clippy::too_many_arguments)]
    pub fn go(&mut self, prefs: &ViewerPreferences, id: &str, next: View, w: f64, h: f64, stage_w: f64, stage_h: f64) -> View {
        let target = clamp_view(View { zoom: next.zoom.clamp(MIN_ZOOM, MAX_ZOOM), ..next }, w, h, stage_w, stage_h);
        if prefs.remember_zoom && self.last_mode == FitMode::Smart {
            self.remembered.insert(id.to_owned(), target);
        }
        target
    }
}

/// A key as the viewer hears it (DOM's `key` and `code`).
pub use crate::grid::Key;

/// What a key in the viewer does.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewerCommand {
    Close,
    ToggleGray,
    ToggleNavigator,
    PlayPause,
    Mute,
    /// Frames (1/30 s) to step, paused.
    Frame(f64),
    Speed {
        up: bool,
    },
    Volume(f64),
    /// Seconds; [`seek_step`] of a full notch, at least 1 s.
    Seek {
        forward: bool,
    },
    Step(i64),
    First,
    Last,
    Pan(f64),
    Ladder {
        up: bool,
    },
    ActualSize,
    Fit,
    ToggleFitWindow,
    Rotate,
    Flip,
    Rate(u8),
}

/// The viewer's keyboard handler (`keyDown`). `kind` is the item's file kind.
pub fn viewer_key(key: &Key, kind: crate::model::FileKind, readonly: bool) -> Option<ViewerCommand> {
    use crate::model::FileKind;
    let name = key.key.as_str();
    let lower = name.to_lowercase();
    let media = matches!(kind, FileKind::Video | FileKind::Audio);
    if name == "Escape" || (name == "Enter" && !key.r#mod && !key.shift) {
        return Some(ViewerCommand::Close);
    }
    if key.r#mod && key.alt && key.code == "KeyG" {
        return Some(ViewerCommand::ToggleGray);
    }
    if key.r#mod && key.alt && key.code == "Digit8" {
        return Some(ViewerCommand::ToggleNavigator);
    }
    if media {
        match name {
            // `k` as well (YouTube's): in the app's Vim mode Space is the leader.
            " " | "k" => return Some(ViewerCommand::PlayPause),
            "m" | "M" if !key.r#mod => return Some(ViewerCommand::Mute),
            "[" | "]" | "{" | "}" => {
                return Some(ViewerCommand::Frame(if name == "]" || name == "}" { 1. } else { -1. } * if key.shift { 10. } else { 1. }));
            }
            ">" | "<" if key.shift => return Some(ViewerCommand::Speed { up: name == ">" }),
            "ArrowUp" | "ArrowDown" if key.r#mod => return Some(ViewerCommand::Volume(if name == "ArrowUp" { 0.05 } else { -0.05 })),
            "ArrowLeft" | "ArrowRight" if key.r#mod => return Some(ViewerCommand::Seek { forward: name == "ArrowRight" }),
            _ => {}
        }
    }
    if name == "ArrowRight" || (!key.r#mod && lower == "d") {
        return Some(ViewerCommand::Step(1));
    }
    if name == "ArrowLeft" || (!key.r#mod && lower == "a") {
        return Some(ViewerCommand::Step(-1));
    }
    if name == "Home" {
        return Some(ViewerCommand::First);
    }
    if name == "End" {
        return Some(ViewerCommand::Last);
    }
    if kind == FileKind::Image {
        if name == "ArrowUp" || (!key.r#mod && lower == "w") {
            return Some(ViewerCommand::Pan(150.));
        }
        if name == "ArrowDown" || (!key.r#mod && lower == "s") {
            return Some(ViewerCommand::Pan(-150.));
        }
        match name {
            "+" | "=" => return Some(ViewerCommand::Ladder { up: true }),
            "-" | "_" => return Some(ViewerCommand::Ladder { up: false }),
            "0" if key.r#mod => return Some(ViewerCommand::ActualSize),
            "9" if key.r#mod => return Some(ViewerCommand::Fit),
            "`" => return Some(ViewerCommand::ToggleFitWindow),
            _ => {}
        }
        if key.shift && key.code == "KeyR" {
            return Some(ViewerCommand::Rotate);
        }
        if key.shift && key.code == "KeyF" {
            return Some(ViewerCommand::Flip);
        }
    }
    if name.len() == 1
        && let Some(rating @ 0..=5) = name.chars().next().and_then(|c| c.to_digit(10))
        && !key.r#mod
        && !readonly
    {
        return Some(ViewerCommand::Rate(rating as u8));
    }
    if name == " " {
        return Some(ViewerCommand::Close);
    }
    None
}

/// Clips up to 30 s loop (when the setting is on).
pub fn loops(prefs: &ViewerPreferences, duration: f64) -> bool {
    prefs.loop_short && duration <= 30.
}
