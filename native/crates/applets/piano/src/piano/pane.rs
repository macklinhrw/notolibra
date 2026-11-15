//! The Piano applet's pane (`src/piano/PianoPane.tsx`, `piano.css`): the
//! bar (the device with its dot, or "Connect a MIDI keyboard"; Record, then
//! the time and notes with × and Stop), the notice (where a take was saved,
//! with Open), the chord in large type with the sounding notes beneath, the
//! rising trail, and the 88 keys with the Pedal label.
//!
//! - **Keys** light in the accent while held, and softly while the pedal
//!   holds them; each C is labelled, middle C (C4) in bold. The keyboard is
//!   painted from `piano::model::keyboard_layout` as the SVG is drawn, in
//!   the SVG's units scaled to the pane's width.
//! - **The trail** ([`Trail`]) is a view of its own that animates only while
//!   a stroke is in view; bars rise at 1.6 key heights per second, fainter
//!   for softer notes, fading toward the top as the CSS mask fades them.
//! - **Redraws:** the pane redraws once per batch of MIDI messages; the
//!   recording's clock (a view of its own) ticks four times a second while
//!   recording. An idle piano draws nothing.

use super::{Piano, now_ms};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use piano::model::{
    HIGHEST_KEY, Key, LOWEST_KEY, chord_name, clock, display_name, duration_of, keyboard_layout, note_name, recording_note, recording_title,
};
use piano::session::Access;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// How fast the trail rises, in key heights per second.
const RISE: f32 = 1.6;
/// The SVG's units: a white key is 10 wide, 54 tall; a black key 34 tall.
const UNIT: f32 = 10.;
const WHITE_HEIGHT: f32 = 54.;
const BLACK_HEIGHT: f32 = 34.;

static LAYOUT: LazyLock<(Vec<Key>, u32)> = LazyLock::new(|| keyboard_layout(LOWEST_KEY, HIGHEST_KEY));

/// What the applet asks of the workspace.
#[derive(Clone, Debug)]
pub enum PianoEvent {
    /// Opens a vault note, kept.
    OpenNote(String),
}

struct Notice {
    text: String,
    path: Option<String>,
    error: bool,
}

pub struct PianoPane {
    piano: Entity<Piano>,
    pub focus_handle: FocusHandle,
    trail: Entity<Trail>,
    clock: Entity<RecordingClock>,
    notice: Option<Notice>,
    /// When the pane last drew, and the keys it showed lit (verification runs).
    pub drawn: (Option<Instant>, Vec<u8>, u64),
    pub renders: u64,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PianoEvent> for PianoPane {}

impl PianoPane {
    pub fn new(cx: &mut Context<Self>) -> PianoPane {
        let piano = Piano::get(cx);
        let trail = cx.new(|cx| Trail::new(piano.clone(), cx));
        let clock = cx.new(|cx| RecordingClock::new(piano.clone(), cx));
        let subscriptions = vec![cx.observe(&piano, |_, _, cx| cx.notify())];
        PianoPane {
            piano,
            focus_handle: cx.focus_handle(),
            trail,
            clock,
            notice: None,
            drawn: (None, Vec::new(), 0),
            renders: 0,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Record: armed now; it starts at the first key or pedal press.
    pub fn record(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.piano.read(cx).with(|s| s.start_recording(now_ms()));
        self.piano.update(cx, |_, cx| cx.notify());
    }

    /// ×: the take is dropped.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.piano.read(cx).with(|s| s.discard_recording());
        self.piano.update(cx, |_, cx| cx.notify());
    }

    /// Stop: the take is saved as a note in the Piano folder.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let now = now_ms();
        let take = self.piano.read(cx).with(|s| s.stop_recording(now));
        self.piano.update(cx, |_, cx| cx.notify());
        let Some(take) = take else {
            self.notice = Some(Notice { text: "Nothing was played, so nothing was saved.".into(), path: None, error: false });
            cx.notify();
            return;
        };
        // When the first note was played, on the wall clock.
        let started = chrono::Local::now() - chrono::Duration::milliseconds((now_ms() - take.started_at).max(0.) as i64);
        let started = started.naive_local();
        let notes = take.played.iter().filter(|p| p.is_note()).count();
        let summary = format!("{} · {notes} notes", clock(duration_of(&take.played)));
        let content = recording_note(&take.played, started, take.device.as_deref());
        let title = recording_title(started);
        let folder = crate::applet_notes::folder_setting(&crate::appearance::settings(cx).piano_folder, "Piano");
        let Some(vault) = crate::appearance::vault(cx).map(std::path::Path::to_owned) else { return };
        let now = chrono::Local::now().naive_local();
        let task = cx.background_executor().spawn(async move {
            let created = crate::kind_notes::create(&vault, &folder, &title, &content, now, crate::kind_notes::Taken::Number)?;
            crate::index::of(&vault).touched([created.path.clone()]);
            Ok::<_, String>(created.path)
        });
        cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |this, cx| {
                this.notice = Some(match saved {
                    Ok(path) => Notice { text: format!("Saved {summary} to {path}"), path: Some(path), error: false },
                    Err(error) => Notice { text: error, path: None, error: true },
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn notice_for_test(&self) -> Option<(String, Option<String>)> {
        self.notice.as_ref().map(|n| (n.text.clone(), n.path.clone()))
    }

    pub fn open_notice_for_test(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.notice.as_ref().and_then(|n| n.path.clone()) {
            cx.emit(PianoEvent::OpenNote(path));
        }
    }

    /// The bar's status, the chord and the notes beneath it, as drawn.
    pub fn shown_for_test(&self, cx: &App) -> (String, String, String, bool, Option<String>) {
        let piano = self.piano.read(cx);
        piano.with(|s| {
            let sounding = s.sounding();
            let chord = chord_name(sounding.iter().copied());
            let big = chord.clone().unwrap_or_else(|| if sounding.len() == 1 { display_name(sounding[0]) } else { String::new() });
            let small = if chord.is_some() || sounding.len() > 1 {
                sounding.iter().map(|n| display_name(*n)).collect::<Vec<_>>().join("  ")
            } else {
                String::new()
            };
            (
                status(s).0,
                big,
                small,
                s.pedal,
                s.recording.map(|r| match r.started_at {
                    None => "Play to start recording".to_owned(),
                    Some(started) => format!(
                        "{} · {} {}",
                        clock(((now_ms() - started) / 1000.).max(0.)),
                        r.notes,
                        if r.notes == 1 { "note" } else { "notes" }
                    ),
                }),
            )
        })
    }

    /// Each lit key's state: `held` or `sustained`.
    pub fn key_state_for_test(&self, note: u8, cx: &App) -> Option<&'static str> {
        self.piano.read(cx).with(|s| {
            if s.held.contains_key(&note) {
                Some("held")
            } else if s.sustained.contains(&note) {
                Some("sustained")
            } else {
                None
            }
        })
    }

    pub fn trail_strokes_for_test(&self, cx: &App) -> usize {
        self.piano.read(cx).with(|s| s.strokes.len())
    }
}

/// The status text and whether the dot is lit.
fn status(s: &piano::session::Session) -> (String, bool) {
    match s.access {
        Access::Unsupported => ("MIDI isn’t available here".into(), false),
        Access::Denied => ("MIDI access was refused".into(), false),
        Access::Idle | Access::Requesting => ("Looking for MIDI devices…".into(), false),
        Access::Ready if s.devices.is_empty() => ("Connect a MIDI keyboard".into(), false),
        Access::Ready if s.devices.len() == 1 => (s.devices[0].clone(), true),
        Access::Ready => (format!("{} MIDI devices", s.devices.len()), true),
    }
}

impl Focusable for PianoPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The colours the keyboard is drawn in (`.piano-pane`'s custom properties).
#[derive(Clone, Copy)]
struct KeyColors {
    ivory: Hsla,
    ebony: Hsla,
    accent: Hsla,
    ebony_stroke: Hsla,
    label: Hsla,
    middle: Hsla,
}

impl KeyColors {
    fn new(pal: ::ui::Colors, cx: &App) -> KeyColors {
        let colors = ::ui::colors(cx);
        let note_surface = colors.document;
        let ivory = ::ui::mix(pal.surface, pal.foreground, 0.84);
        let ebony = ::ui::mix(gpui_kit::black(), note_surface, 0.70);
        KeyColors {
            ivory,
            ebony,
            accent: pal.accent,
            ebony_stroke: ::ui::mix(pal.foreground, ebony, 0.6),
            label: ::ui::mix(ivory, pal.surface, 0.55),
            middle: pal.surface,
        }
    }
}

/// Paints the 88 keys in `bounds` (the SVG scaled to its width).
fn paint_keyboard(bounds: Bounds<Pixels>, lit: &[(u8, bool)], colors: KeyColors, window: &mut Window, cx: &mut App) {
    let (keys, whites) = &*LAYOUT;
    let scale = f32::from(bounds.size.width) / (*whites as f32 * UNIT);
    let at = |x: f32, y: f32| point(bounds.left() + px(x * scale), bounds.top() + px(y * scale));
    let state = |note: u8| lit.iter().find(|(n, _)| *n == note).map(|(_, held)| *held);
    // The top edge's accent line (`box-shadow: 0 -1px 0`).
    window.paint_quad(fill(
        Bounds::new(point(bounds.left(), bounds.top() - px(1.)), size(bounds.size.width, px(1.))),
        colors.accent.opacity(0.3),
    ));
    for key in keys.iter().filter(|k| !k.black) {
        let fill_color = match state(key.note) {
            Some(true) => colors.accent,
            Some(false) => ::ui::mix(colors.ivory, colors.accent, 0.45),
            None => colors.ivory,
        };
        let origin = at(key.x * UNIT + 0.4, -3.);
        let rect = Bounds::new(origin, size(px((UNIT - 0.8) * scale), px((WHITE_HEIGHT + 3. - 0.4) * scale)));
        window.paint_quad(fill(rect, fill_color).corner_radii(px(1.4 * scale)));
    }
    let font = font(::ui::FONT);
    for key in keys.iter().filter(|k| !k.black && k.note % 12 == 0) {
        let middle = key.note == 60;
        let mut font = font.clone();
        if middle {
            font.weight = FontWeight::SEMIBOLD;
        }
        let text: SharedString = note_name(key.note).into();
        let color = if middle { colors.middle } else { colors.label };
        let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
        let size_px = px(4. * scale);
        let line = window.text_system().shape_line(text, size_px, &[run], None);
        let center = at(key.x * UNIT + UNIT / 2., WHITE_HEIGHT - 4.);
        let origin = point(center.x - line.width / 2., center.y - size_px * 0.85);
        let _ = line.paint(origin, size_px, TextAlign::Left, None, window, cx);
    }
    for key in keys.iter().filter(|k| k.black) {
        let fill_color = match state(key.note) {
            Some(true) => colors.accent,
            Some(false) => ::ui::mix(colors.ebony, colors.accent, 0.45),
            None => colors.ebony,
        };
        let origin = at(key.x * UNIT, -3.);
        let rect = Bounds::new(origin, size(px(key.width * UNIT * scale), px((BLACK_HEIGHT + 3.) * scale)));
        window.paint_quad(
            fill(rect, fill_color)
                .corner_radii(px(1. * scale))
                .border_widths(px((0.25 * scale).max(0.5)))
                .border_color(colors.ebony_stroke),
        );
    }
}

impl Render for PianoPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let pal = *::ui::colors(cx);
        let (status_text, on, devices, lit, pedal, recording, sounding, version) = self.piano.read(cx).with(|s| {
            let (text, on) = status(s);
            let lit: Vec<(u8, bool)> = s.held.keys().map(|n| (*n, true)).chain(s.sustained.iter().map(|n| (*n, false))).collect();
            (text, on, s.devices.clone(), lit, s.pedal, s.recording, s.sounding(), s.version)
        });
        self.drawn = (Some(Instant::now()), lit.iter().filter(|(_, held)| *held).map(|(n, _)| *n).collect(), version);
        let _ = window;
        let chord = chord_name(sounding.iter().copied());
        let big = chord.clone().unwrap_or_else(|| if sounding.len() == 1 { display_name(sounding[0]) } else { String::new() });
        let small = if chord.is_some() || sounding.len() > 1 {
            sounding.iter().map(|n| display_name(*n)).collect::<Vec<_>>().join("  ")
        } else if sounding.is_empty() && !devices.is_empty() {
            "Play something".into()
        } else {
            String::new()
        };
        let green = pal.success;
        let dot = div().flex_none().size(px(7.)).rounded_full().map(|d| {
            if on {
                d.bg(green).shadow(vec![BoxShadow {
                    color: green.opacity(0.22),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            } else {
                d.bg(pal.muted_foreground).opacity(0.6)
            }
        });
        let status_view = div()
            .id("piano-status")
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_color(if on { pal.foreground } else { pal.muted_foreground })
            .when(!devices.is_empty(), |d| d.tooltip(::ui::tip(devices.join(", "))))
            .child(dot)
            .child(div().min_w_0().overflow_hidden().text_ellipsis().child(status_text));
        let pill = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(7.))
                .pl(px(11.))
                .pr(px(13.))
                .py(px(5.))
                .rounded(px(16.))
                .border_1()
                .border_color(pal.input)
                .bg(pal.surface)
                .text_color(pal.foreground)
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.tool_hover))
        };
        let mut bar = div().flex().items_center().gap(px(8.)).min_h(px(32.)).child(status_view).child(div().flex_1());
        if recording.is_some() {
            bar = bar
                .child(self.clock.clone().cached(StyleRefinement::default()))
                .child(
                    ::ui::Button::new("piano-discard")
                        .icon("x")
                        .quiet()
                        .tooltip("Discard recording")
                        .on_click(cx.listener(|this, _, _, cx| this.discard(cx))),
                )
                .child(
                    pill("piano-stop")
                        .child(::ui::Icon::filled("square").size_px(px(11.)).color(pal.foreground))
                        .child("Stop")
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                );
        } else {
            bar = bar.child(
                pill("piano-record")
                    .child(::ui::Icon::filled("circle").size_px(px(13.)).color(pal.danger))
                    .child("Record")
                    .on_click(cx.listener(|this, _, _, cx| this.record(cx))),
            );
        }
        let notice = self.notice.as_ref().map(|notice| {
            let path = notice.path.clone();
            div().flex().justify_center().mt(px(8.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w_0()
                    .max_w_full()
                    .pl(px(12.))
                    .pr(px(6.))
                    .py(px(5.))
                    .rounded(px(10.))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(pal.border)
                    .text_size(px(12.5))
                    .text_color(if notice.error { pal.danger } else { pal.muted_foreground })
                    .child(div().min_w_0().child(notice.text.clone()))
                    .children(path.map(|path| {
                        div()
                            .id("piano-open")
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(9.))
                            .py(px(3.))
                            .rounded(px(7.))
                            .bg(pal.hover)
                            .text_color(pal.foreground)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.tool_hover).text_color(pal.hover_foreground))
                            .child(::ui::Icon::new("file-text").size_px(px(13.)).color(pal.foreground))
                            .child("Open")
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(PianoEvent::OpenNote(path.clone()))))
                    })),
            )
        });
        let stage = div()
            .relative()
            .flex_1()
            .min_h(px(120.))
            .child(self.trail.clone().cached(StyleRefinement::default().absolute().top_0().left_0().size_full()))
            .child(
                div()
                    .absolute()
                    .top(relative(0.12))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(div().min_h(px(40.)).text_size(px(56.)).font_weight(FontWeight::LIGHT).line_height(relative(1.15)).child(big))
                    .child(
                        div()
                            .min_h(px(20.))
                            .text_size(px(14.))
                            .text_color(pal.muted_foreground)
                            .whitespace_nowrap()
                            .font_features(::ui::tabular())
                            .child(small),
                    ),
            );
        let colors = KeyColors::new(pal, cx);
        let keys = canvas(|_, _, _| {}, move |bounds, _, window, cx| paint_keyboard(bounds, &lit, colors, window, cx)).w_full().h_full();
        let keyboard = div()
            .relative()
            .w_full()
            .child(
                // The SVG's aspect ratio, `max-height: 40vh`.
                div()
                    .w_full()
                    .h(px(0.))
                    .pb(relative(WHITE_HEIGHT / (LAYOUT.1 as f32 * UNIT)))
                    .relative()
                    .child(div().absolute().top_0().left_0().size_full().child(keys)),
            )
            .child(
                div()
                    .absolute()
                    .right_0()
                    .bottom(px(-18.))
                    .text_size(px(11.))
                    .map(|d| {
                        if pedal { d.text_color(pal.accent).font_weight(FontWeight::SEMIBOLD) } else { d.text_color(pal.muted_foreground) }
                    })
                    .child("Pedal"),
            );
        div()
            .id("piano-pane")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .pt(px(14.))
            .px(px(20.))
            .pb(px(20.))
            .bg(::ui::colors(cx).document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .child(bar)
            .children(notice)
            .child(stage)
            .child(keyboard)
    }
}

/// The recording's time and count (`.piano-recording`), ticking four times
/// a second while it runs, with its blinking dot.
pub struct RecordingClock {
    piano: Entity<Piano>,
    ticking: Option<Task<()>>,
    _subscription: Subscription,
}

impl RecordingClock {
    fn new(piano: Entity<Piano>, cx: &mut Context<Self>) -> RecordingClock {
        let subscription = cx.observe(&piano, |_, _, cx| cx.notify());
        RecordingClock { piano, ticking: None, _subscription: subscription }
    }
}

impl Render for RecordingClock {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let recording = self.piano.read(cx).with(|s| s.recording);
        let started = recording.and_then(|r| r.started_at);
        match (started, &self.ticking) {
            (Some(_), None) => {
                self.ticking = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                }));
            }
            (None, Some(_)) => self.ticking = None,
            _ => {}
        }
        let Some(recording) = recording else { return div() };
        let text = match started {
            None => "Play to start recording".to_owned(),
            Some(started) => format!(
                "{} · {} {}",
                clock(((now_ms() - started) / 1000.).max(0.)),
                recording.notes,
                if recording.notes == 1 { "note" } else { "notes" }
            ),
        };
        // `piano-blink`: 1.2 s, dimmest halfway, stepped with the clock.
        let phase = (now_ms() / 1200.).fract() as f32;
        let opacity = if started.is_some() { 1. - 0.7 * (1. - (phase * 2. - 1.).abs()) } else { 1. };
        let dot = div()
            .flex_none()
            .size(px(8.))
            .rounded_full()
            .map(|d| if started.is_some() { d.bg(pal.danger).opacity(opacity) } else { d.border(px(1.5)).border_color(pal.danger) });
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .whitespace_nowrap()
            .font_features(::ui::tabular())
            .text_color(pal.foreground)
            .child(dot)
            .child(text)
    }
}

/// The rising trail (`Trail`): bars from the keys, as long as each key was
/// held, fading toward the top. Animates only while a stroke is in view.
pub struct Trail {
    piano: Entity<Piano>,
    _subscription: Subscription,
}

impl Trail {
    fn new(piano: Entity<Piano>, cx: &mut Context<Self>) -> Trail {
        let subscription = cx.observe(&piano, |_, _, cx| cx.notify());
        Trail { piano, _subscription: subscription }
    }
}

impl Render for Trail {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = ::ui::colors(cx).accent;
        let session = self.piano.read(cx).session.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let (keys, whites) = &*LAYOUT;
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let unit = width / *whites as f32;
                let speed = unit * 5.4 * RISE / 1000.;
                let now = now_ms();
                let strokes = {
                    let mut session = session.lock().unwrap();
                    session.prune_strokes(now - (height / speed.max(0.0001)) as f64);
                    session.strokes.clone()
                };
                for stroke in &strokes {
                    let Some(key) = keys.iter().find(|k| k.note == stroke.note) else { continue };
                    let top = height - ((now - stroke.start) as f32) * speed;
                    let bottom = height - ((now - stroke.end.unwrap_or(now)) as f32) * speed;
                    let inset = if key.black { unit * 0.08 } else { unit * 0.14 };
                    let alpha = 0.35 + 0.65 * stroke.velocity as f32 / 127.;
                    let x = key.x * unit + inset;
                    let w = key.width * unit - inset * 2.;
                    let (top, bottom) = (top.max(0.), bottom.min(height));
                    let length = (bottom - top).max(2.);
                    // The mask: opaque up to 55% of the height, then fading to the top.
                    let fade = |y: f32| {
                        let from_bottom = (height - y) / height;
                        if from_bottom <= 0.55 { 1. } else { (1. - (from_bottom - 0.55) / 0.45).clamp(0., 1.) }
                    };
                    // Solid below the mask's edge, a gradient above it (the
                    // mask is linear there), split where it starts fading.
                    let radius = px((unit * 0.25).min(4.));
                    let edge = height * 0.45;
                    let bottom = top + length;
                    let color = |y: f32| accent.opacity(alpha * fade(y));
                    let rect =
                        |y0: f32, y1: f32| Bounds::new(point(bounds.left() + px(x), bounds.top() + px(y0)), size(px(w), px(y1 - y0)));
                    let round = |top_end: bool, bottom_end: bool| Corners {
                        top_left: if top_end { radius } else { px(0.) },
                        top_right: if top_end { radius } else { px(0.) },
                        bottom_left: if bottom_end { radius } else { px(0.) },
                        bottom_right: if bottom_end { radius } else { px(0.) },
                    };
                    if top < edge {
                        let split = bottom.min(edge);
                        let gradient = linear_gradient(180., linear_color_stop(color(top), 0.), linear_color_stop(color(split), 1.));
                        window.paint_quad(quad(
                            rect(top, split),
                            round(true, split >= bottom),
                            gradient,
                            px(0.),
                            transparent_black(),
                            BorderStyle::Solid,
                        ));
                    }
                    if bottom > edge {
                        let start = top.max(edge);
                        window.paint_quad(fill(rect(start, bottom), color(bottom)).corner_radii(round(start <= top, true)));
                    }
                }
                if !strokes.is_empty() {
                    window.request_animation_frame();
                }
                let _ = cx;
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}
