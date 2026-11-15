//! A Piano recording's notes as a piano roll that plays (docs/piano.md,
//! Recordings in notes): the `midi-notes` block of a recording note, drawn
//! in place of its text by the note editor.
//!
//! - The roll: time across, pitch up, each note a bar shaded by how hard it
//!   was played; rows of black keys darker, each C named at the left.
//! - The overview above it: the whole recording in the roll's width, the
//!   part shown framed. A click or drag there moves the roll.
//! - Play (Space, or the button) plays from the playhead on the piano
//!   Settings → Music chooses (Ivory when it's on and installed, else the
//!   built-in piano), with the pedal; the roll follows the playhead. A click
//!   in the roll moves the playhead there. Sideways scrolling moves along.
//! - `</>` shows the block's text in the note ([`RollEvent::EditSource`]).

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use piano::model::Played;
use std::time::Duration;
use ui::StyledExt as _;

/// The roll's heights: its toolbar, the overview, and a semitone.
const TOOLBAR: f32 = 32.;
const OVERVIEW: f32 = 28.;
const ROW: f32 = 4.;
/// Pixels a second at zoom 1.
const PER_SECOND: f32 = 60.;
/// The frame around them: padding, gaps and border.
const CHROME: f32 = 14.;
/// The gutter left of the roll, for the C names.
const GUTTER: f32 = 30.;

pub enum RollEvent {
    /// Show the note list as text, to edit it.
    EditSource,
}

impl EventEmitter<RollEvent> for Roll {}

pub struct Roll {
    source: String,
    notes: Vec<Played>,
    /// The lowest and highest key shown.
    low: u8,
    high: u8,
    /// Where the last note ends, in seconds.
    length: f64,
    focus: FocusHandle,
    /// The time at the roll's left edge, seconds.
    left: f64,
    /// Zoom: 1 is [`PER_SECOND`] pixels a second.
    zoom: f32,
    /// Where Play starts, and while playing where it is.
    position: f64,
    #[cfg(target_os = "macos")]
    player: Option<score::playback::Player>,
    /// Waiting for these sounds to load before playing.
    loading: Option<Vec<String>>,
    _playing: Option<Task<()>>,
    /// The roll's width, from the last paint.
    width: f32,
    /// Window bounds of the overview and the roll, from the last paint.
    overview_bounds: Bounds<Pixels>,
    roll_bounds: Bounds<Pixels>,
    dragging_overview: bool,
}

/// The block's height for a note list, so the note can lay it out before
/// the roll exists.
pub fn height_for(source: &str) -> f32 {
    let (low, high) = range(&piano::model::parse_note_list(source));
    TOOLBAR + OVERVIEW + CHROME + (high - low + 1) as f32 * ROW
}

/// The keys shown: the notes played, out to whole octaves, at least two.
fn range(notes: &[Played]) -> (u8, u8) {
    let keys = notes.iter().filter_map(|p| match p {
        Played::Note { note, .. } => Some(*note),
        _ => None,
    });
    let (low, high) = keys.fold((u8::MAX, 0u8), |(lo, hi), k| (lo.min(k), hi.max(k)));
    if low > high {
        return (48, 72);
    }
    let low = (low / 12) * 12;
    let high = ((high / 12) * 12 + 11).max(low + 23).min(127);
    (low, high)
}

impl Roll {
    pub fn new(source: &str, cx: &mut Context<Self>) -> Roll {
        let mut roll = Roll {
            source: String::new(),
            notes: Vec::new(),
            low: 48,
            high: 72,
            length: 0.,
            focus: cx.focus_handle(),
            left: 0.,
            zoom: 1.,
            position: 0.,
            #[cfg(target_os = "macos")]
            player: None,
            loading: None,
            _playing: None,
            width: 600.,
            overview_bounds: Bounds::default(),
            roll_bounds: Bounds::default(),
            dragging_overview: false,
        };
        roll.set_source(source, cx);
        roll
    }

    /// The block's text changed (an edit in the note, or the file).
    pub fn set_source(&mut self, source: &str, cx: &mut Context<Self>) {
        if self.source == source {
            return;
        }
        self.source = source.to_owned();
        self.notes = piano::model::parse_note_list(source);
        (self.low, self.high) = range(&self.notes);
        self.length = self.notes.iter().map(|p| p.start() + p.length()).fold(0., f64::max);
        self.position = self.position.min(self.length);
        cx.notify();
    }

    /// `</>`: the note list as text, to edit it.
    pub fn edit_source(&mut self, cx: &mut Context<Self>) {
        cx.emit(RollEvent::EditSource);
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn notes(&self) -> usize {
        self.notes.iter().filter(|p| p.is_note()).count()
    }

    pub fn playing(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.player.is_some();
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// The playhead, seconds.
    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn loading(&self) -> Option<&Vec<String>> {
        self.loading.as_ref()
    }

    fn per_second(&self) -> f32 {
        PER_SECOND * self.zoom
    }

    /// Seconds the roll shows across.
    fn span(&self) -> f64 {
        ((self.width - GUTTER).max(1.) / self.per_second()) as f64
    }

    fn clamp_left(&mut self) {
        let most = (self.length - self.span() * 0.9).max(0.);
        self.left = self.left.clamp(0., most);
    }

    /// The piano that plays recordings: Ivory when Settings → Music turns it
    /// on and it's installed, else the built-in one.
    #[cfg(target_os = "macos")]
    fn sound(&self) -> score::perform::Sound {
        let library = score::perform::library();
        if library.ivory && score::playback::installed().ivory { score::perform::Sound::Ivory } else { score::perform::Sound::BuiltIn }
    }

    fn sound_label(&self) -> &'static str {
        #[cfg(target_os = "macos")]
        if self.sound() == score::perform::Sound::Ivory {
            return "Ivory";
        }
        "Built-in piano"
    }

    /// The recording as the engine plays it: one beat a second.
    #[cfg(target_os = "macos")]
    fn performance(&self, sound: score::perform::Sound) -> score::perform::Performance {
        use score::perform::{Event, Part, Performance, Tempo};
        let mut events = vec![Event { seconds: 0., bytes: [0xc0, 0, 0], setup: true }];
        for played in &self.notes {
            match *played {
                Played::Note { start, length, note, velocity } => {
                    events.push(Event { seconds: start, bytes: [0x90, note, velocity.max(1)], setup: false });
                    events.push(Event { seconds: (start + length - 0.002).max(start + 0.001), bytes: [0x80, note, 0], setup: false });
                }
                // The pedal's state is sent even when playing starts later.
                Played::Pedal { start, length } => {
                    events.push(Event { seconds: start, bytes: [0xb0, 64, 127], setup: true });
                    events.push(Event { seconds: start + length, bytes: [0xb0, 64, 0], setup: true });
                }
            }
        }
        let rank = |e: &Event| if e.bytes[0] & 0xf0 == 0x80 { 0 } else { 1 };
        events.sort_by(|a, b| a.seconds.total_cmp(&b.seconds).then(rank(a).cmp(&rank(b))));
        Performance { parts: vec![Part { sound, events }], tempo: Tempo::constant(60.) }
    }

    /// Plays from the playhead, or stops.
    #[cfg(target_os = "macos")]
    pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.player.take().is_some() || self.loading.take().is_some() {
            self._playing = None;
            cx.notify();
            return;
        }
        if self.notes.is_empty() {
            return;
        }
        if self.position >= self.length - 0.01 {
            self.position = 0.;
        }
        let Ok(engine) = score::playback::engine() else { return };
        let sound = self.sound();
        let wanted = [sound, score::perform::Sound::BuiltIn];
        if let score::playback::Readiness::Loading(names) = engine.prepare(&wanted) {
            self.loading = Some(names);
            self._playing = Some(cx.spawn(async move |this: WeakEntity<Roll>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let waiting = this
                        .update(cx, |this, cx| {
                            if this.loading.is_none() {
                                return false;
                            }
                            match engine.prepare(&wanted) {
                                score::playback::Readiness::Ready => {
                                    this.loading = None;
                                    this.start(cx);
                                    false
                                }
                                score::playback::Readiness::Loading(_) => true,
                            }
                        })
                        .unwrap_or(false);
                    if !waiting {
                        break;
                    }
                }
            }));
            cx.notify();
            return;
        }
        self.start(cx);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn toggle_play(&mut self, _: &mut Context<Self>) {}

    #[cfg(target_os = "macos")]
    fn start(&mut self, cx: &mut Context<Self>) {
        let Ok(engine) = score::playback::engine() else { return };
        let sound = engine.usable(self.sound());
        let performance = self.performance(sound);
        match score::playback::Player::start(&performance, self.position, self.length) {
            Ok(player) => {
                self.player = Some(player);
                self._playing = Some(cx.spawn(async move |this: WeakEntity<Roll>, cx: &mut AsyncApp| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(16)).await;
                        let going = this
                            .update(cx, |this, cx| {
                                let Some(player) = &this.player else { return false };
                                if player.finished() {
                                    this.player = None;
                                    cx.notify();
                                    return false;
                                }
                                this.position = player.beats().max(0.);
                                this.follow();
                                cx.notify();
                                true
                            })
                            .unwrap_or(false);
                        if !going {
                            break;
                        }
                    }
                }));
            }
            Err(error) => log::warn!("roll: can't play: {error}"),
        }
        cx.notify();
    }

    /// Keeps the playhead in view: a page on when it nears the right edge.
    fn follow(&mut self) {
        let span = self.span();
        if self.position > self.left + span * 0.85 || self.position < self.left {
            self.left = self.position - span * 0.1;
            self.clamp_left();
        }
    }

    /// Moves the playhead (and plays on from there if playing).
    fn seek(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.position = seconds.clamp(0., self.length);
        #[cfg(target_os = "macos")]
        if self.player.take().is_some() {
            self.start(cx);
        }
        cx.notify();
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        // Zoom about the playhead when it's in view, else the middle.
        let anchor = if self.position >= self.left && self.position <= self.left + self.span() {
            self.position
        } else {
            self.left + self.span() / 2.
        };
        let fraction = (anchor - self.left) / self.span();
        self.zoom = zoom.clamp(0.1, 8.);
        self.left = anchor - fraction * self.span();
        self.clamp_left();
        cx.notify();
    }

    fn overview_seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let b = self.overview_bounds;
        if b.size.width <= px(0.) || self.length <= 0. {
            return;
        }
        let fraction = (f32::from(x - b.left()) / f32::from(b.size.width)).clamp(0., 1.) as f64;
        self.left = fraction * self.length - self.span() / 2.;
        self.clamp_left();
        cx.notify();
    }

    fn time_label(seconds: f64) -> String {
        let s = seconds.max(0.).floor() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }

    fn paint_overview(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let c = ui::colors(cx);
        window.paint_quad(fill(bounds, c.surface_sunken).corner_radii(px(4.)));
        if self.length <= 0. {
            return;
        }
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let x_of = |t: f64| bounds.left() + px((t / self.length) as f32 * w);
        let rows = (self.high - self.low + 1) as f32;
        for played in &self.notes {
            if let Played::Note { start, length, note, velocity } = *played {
                let y = bounds.top() + px(2. + (self.high - note) as f32 / rows * (h - 4.));
                let width = px(((length / self.length) as f32 * w).max(1.));
                window.paint_quad(fill(
                    Bounds::new(point(x_of(start), y), size(width, px(1.5))),
                    c.accent.opacity(0.25 + velocity as f32 / 127. * 0.6),
                ));
            }
        }
        // The part the roll shows.
        let a = x_of(self.left).max(bounds.left());
        let b = x_of(self.left + self.span()).min(bounds.right()).max(a + px(4.));
        let shown = Bounds::new(point(a, bounds.top()), size(b - a, bounds.size.height));
        window.paint_quad(
            fill(shown, c.foreground.opacity(0.06)).corner_radii(px(3.)).border_widths(px(1.)).border_color(c.foreground.opacity(0.35)),
        );
        window.paint_quad(fill(Bounds::new(point(x_of(self.position), bounds.top()), size(px(1.5), bounds.size.height)), c.success));
    }

    fn paint_roll(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let c = ui::colors(cx);
        let per = self.per_second();
        let left = bounds.left() + px(GUTTER);
        let right = bounds.right();
        let x_of = |t: f64| left + px(((t - self.left) as f32) * per);
        let y_of = |note: u8| bounds.top() + px((self.high - note) as f32 * ROW);
        // Rows: black keys darker, a line under each C.
        for note in self.low..=self.high {
            let y = y_of(note);
            if piano::model::is_black(note) {
                window.paint_quad(fill(Bounds::new(point(left, y), size(right - left, px(ROW))), c.foreground.opacity(0.045)));
            }
            if note % 12 == 0 {
                window.paint_quad(fill(
                    Bounds::new(point(bounds.left(), y + px(ROW - 0.5)), size(bounds.size.width, px(0.5))),
                    c.foreground.opacity(0.15),
                ));
            }
        }
        // A line each second (each 10 when zoomed out), stronger each minute.
        let step = if per >= 30. {
            1.
        } else if per >= 6. {
            5.
        } else {
            30.
        };
        let mut t = (self.left / step).floor() * step;
        while t <= self.left + self.span() {
            if t >= self.left {
                let strong = (t % 60.).abs() < 1e-6;
                window.paint_quad(fill(
                    Bounds::new(point(x_of(t), bounds.top()), size(px(0.5), bounds.size.height)),
                    c.foreground.opacity(if strong { 0.2 } else { 0.07 }),
                ));
            }
            t += step;
        }
        // The pedal: a band along the bottom while it's down.
        for played in &self.notes {
            if let Played::Pedal { start, length } = *played {
                if start + length < self.left || start > self.left + self.span() {
                    continue;
                }
                let a = x_of(start).max(left);
                let b = x_of(start + length).min(right);
                window.paint_quad(fill(
                    Bounds::new(point(a, bounds.bottom() - px(3.)), size(b - a, px(3.))),
                    c.muted_foreground.opacity(0.4),
                ));
            }
        }
        // The notes: lit while sounding.
        for played in &self.notes {
            let Played::Note { start, length, note, velocity } = *played else { continue };
            if start + length < self.left || start > self.left + self.span() || note < self.low || note > self.high {
                continue;
            }
            let a = x_of(start).max(left);
            let b = x_of(start + length).min(right);
            if b <= a {
                continue;
            }
            let sounding = self.playing() && self.position >= start && self.position < start + length;
            let colour = if sounding { c.success } else { c.accent.opacity(0.35 + velocity as f32 / 127. * 0.65) };
            window.paint_quad(fill(Bounds::new(point(a, y_of(note) + px(0.5)), size(b - a, px(ROW - 1.))), colour).corner_radii(px(1.)));
        }
        // The playhead.
        if self.position >= self.left && self.position <= self.left + self.span() {
            window.paint_quad(fill(
                Bounds::new(point(x_of(self.position) - px(1.), bounds.top()), size(px(2.), bounds.size.height)),
                c.success,
            ));
        }
    }
}

impl Focusable for Roll {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Roll {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx).clone();
        let entity = cx.entity();
        let rows = (self.high - self.low + 1) as f32;
        let roll_height = rows * ROW;
        let playing = self.playing() || self.loading.is_some();
        let names: Vec<(u8, f32)> = (self.low..=self.high).filter(|n| n % 12 == 0).map(|n| (n, (self.high - n) as f32 * ROW)).collect();
        let overview = {
            let (first, entity) = (entity.clone(), entity.clone());
            canvas(
                move |bounds, _, cx| {
                    first.update(cx, |this, _| this.overview_bounds = bounds);
                },
                {
                    move |bounds, _, window, cx| {
                        let roll = entity.read(cx);
                        roll.paint_overview(bounds, window, cx);
                    }
                },
            )
            .w_full()
            .h(px(OVERVIEW))
        };
        let roll = {
            let (first, entity) = (entity.clone(), entity.clone());
            canvas(
                move |bounds, _, cx| {
                    first.update(cx, |this, _| {
                        this.roll_bounds = bounds;
                        this.width = f32::from(bounds.size.width);
                    });
                },
                {
                    move |bounds, _, window, cx| {
                        let roll = entity.read(cx);
                        roll.paint_roll(bounds, window, cx);
                    }
                },
            )
            .w_full()
            .h(px(roll_height))
        };
        div()
            .id("piano-roll")
            .key_context("PianoRoll")
            .track_focus(&self.focus)
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded(px(6.))
            .border_1()
            .border_color(c.border)
            .bg(c.background)
            // Its own clicks; the wheel still scrolls the note, sideways the roll.
            .block_mouse_except_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let k = &event.keystroke;
                if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                    return;
                }
                match k.key.as_str() {
                    "space" => this.toggle_play(cx),
                    "home" => this.seek(0., cx),
                    "left" => this.seek(this.position - 5., cx),
                    "right" => this.seek(this.position + 5., cx),
                    "-" => this.set_zoom(this.zoom / 1.5, cx),
                    "=" | "+" => this.set_zoom(this.zoom * 1.5, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                // Sideways, or Shift with the wheel: along the recording.
                let along = if event.modifiers.shift { f32::from(delta.y) } else { f32::from(delta.x) };
                if along.abs() > 0.1 {
                    this.left -= (along / this.per_second()) as f64;
                    this.clamp_left();
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .h(px(TOOLBAR - 4.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(c.muted_foreground)
                    .text_style(ui::Type::Small)
                    .child(
                        ui::Button::new("roll-play")
                            .icon(if playing { "square" } else { "play" })
                            .quiet()
                            .small()
                            .tooltip(if playing { "Stop (Space)" } else { "Play from the playhead (Space)" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_play(cx);
                                window.focus(&this.focus, cx);
                            })),
                    )
                    .child(
                        ui::Button::new("roll-start")
                            .icon("skip-back")
                            .quiet()
                            .small()
                            .tooltip("To the start (Home)")
                            .on_click(cx.listener(|this, _, _, cx| this.seek(0., cx))),
                    )
                    .child(div().font_family(ui::MONO).child(format!(
                        "{} / {}",
                        Self::time_label(self.position),
                        Self::time_label(self.length)
                    )))
                    .when_some(self.loading.as_ref(), |row, names| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(ui::Spinner::new("roll-loading").size_px(px(12.)))
                                .child(format!("Loading {}…", names.join(", "))),
                        )
                    })
                    .child(div().flex_1())
                    .child(div().child(self.sound_label()))
                    .child(
                        ui::Button::new("roll-zoom-out")
                            .icon("zoom-out")
                            .quiet()
                            .small()
                            .tooltip("Zoom out (-)")
                            .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom / 1.5, cx))),
                    )
                    .child(
                        ui::Button::new("roll-zoom-in")
                            .icon("zoom-in")
                            .quiet()
                            .small()
                            .tooltip("Zoom in (=)")
                            .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom * 1.5, cx))),
                    )
                    .child(
                        ui::Button::new("roll-source")
                            .icon("code-xml")
                            .quiet()
                            .small()
                            .tooltip("Edit the note list")
                            .on_click(cx.listener(|this, _, _, cx| this.edit_source(cx))),
                    ),
            )
            .child(
                div()
                    .id("roll-overview")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.dragging_overview = true;
                            this.overview_seek(event.position.x, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if this.dragging_overview && event.pressed_button == Some(MouseButton::Left) {
                            this.overview_seek(event.position.x, cx);
                        } else {
                            this.dragging_overview = false;
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging_overview = false))
                    .child(overview),
            )
            .child(
                div()
                    .id("roll-notes")
                    .relative()
                    .cursor(CursorStyle::Arrow)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            let x = f32::from(event.position.x - this.roll_bounds.left()) - GUTTER;
                            if x >= 0. {
                                this.seek(this.left + (x / this.per_second()) as f64, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(roll)
                    .children(names.into_iter().map(|(note, y)| {
                        div()
                            .absolute()
                            .left(px(2.))
                            .top(px(y - 6.))
                            .text_size(px(9.))
                            .line_height(px(10.))
                            .text_color(c.muted_foreground)
                            .child(piano::model::note_name(note))
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_to_the_notes() {
        // C3..C5 played: C3 to B5's octave, 36 rows.
        let source = "# start length note velocity\n0 1 C3 60\n1 1 C5 60\n";
        assert_eq!(super::range(&piano::model::parse_note_list(source)), (48, 83));
        assert_eq!(super::height_for(source), super::TOOLBAR + super::OVERVIEW + super::CHROME + 36. * super::ROW);
        assert_eq!(super::range(&[]), (48, 72));
    }
}
