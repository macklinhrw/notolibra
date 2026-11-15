//! Determinate progress: a bar for a known fraction (imports, downloads).

use gpui_kit::*;

use crate::components::badge::Tone;
use crate::styled::StyledExt as _;

#[derive(IntoElement)]
pub struct Progress {
    value: f32,
    tone: Tone,
    fill: Option<Hsla>,
    height: Pixels,
    style: StyleRefinement,
}

impl Progress {
    /// `value` from 0 to 1 (clamped).
    pub fn new(value: f32) -> Progress {
        Progress {
            value: if value.is_nan() { 0. } else { value.clamp(0., 1.) },
            tone: Tone::Accent,
            fill: None,
            height: px(4.),
            style: StyleRefinement::default(),
        }
    }

    pub fn tone(mut self, tone: Tone) -> Progress {
        self.tone = tone;
        self
    }

    /// A theme role's colour for the fill, when no tone names it (a
    /// label's colour: the note link, the muted text).
    pub fn color(mut self, color: Hsla) -> Progress {
        self.fill = Some(color);
        self
    }

    pub fn height(mut self, height: Pixels) -> Progress {
        self.height = height;
        self
    }
}

impl Styled for Progress {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Progress {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let fill = self.fill.unwrap_or_else(|| self.tone.solid(c).0);
        let bar = div()
            .w_full()
            .h(self.height)
            .rounded_full()
            .overflow_hidden()
            .bg(track_color(c))
            .child(div().h_full().w(relative(self.value)).rounded_full().bg(fill));
        gpui_kit::base::StyledExt::refine_style(bar, &self.style)
    }
}

/// A circular progress dial: a track, and an arc from the top, clockwise,
/// over the fraction (timers, a pomodoro).
#[derive(IntoElement)]
pub struct ProgressRing {
    value: f32,
    diameter: f32,
    stroke: f32,
    inset: f32,
    color: Option<Hsla>,
    track: Option<Hsla>,
    round_caps: bool,
    children: Vec<AnyElement>,
}

impl ProgressRing {
    /// `value` from 0 to 1, in a `diameter` px box.
    pub fn new(value: f32, diameter: f32) -> ProgressRing {
        ProgressRing {
            value: if value.is_nan() { 0. } else { value.clamp(0., 1.) },
            diameter,
            stroke: 4.,
            inset: 2.,
            color: None,
            track: None,
            round_caps: true,
            children: Vec::new(),
        }
    }

    pub fn stroke(mut self, width: f32) -> ProgressRing {
        self.stroke = width;
        self
    }

    /// The circle's distance from the box's edge.
    pub fn inset(mut self, inset: f32) -> ProgressRing {
        self.inset = inset;
        self
    }

    pub fn color(mut self, color: Hsla) -> ProgressRing {
        self.color = Some(color);
        self
    }

    pub fn track(mut self, color: Hsla) -> ProgressRing {
        self.track = Some(color);
        self
    }

    /// Square ends instead of round ones.
    pub fn square_caps(mut self) -> ProgressRing {
        self.round_caps = false;
        self
    }
}

impl ParentElement for ProgressRing {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ProgressRing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let (color, track) = (self.color.unwrap_or(c.accent), self.track.unwrap_or(c.foreground.opacity(0.2)));
        let (diameter, inset, stroke, fraction, caps) = (self.diameter, self.inset, self.stroke, self.value, self.round_caps);
        let dial = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let center = point(bounds.left() + bounds.size.width / 2., bounds.top() + bounds.size.height / 2.);
                let radius = diameter / 2. - inset;
                let at = |angle: f32| point(center.x + px(radius * angle.cos()), center.y + px(radius * angle.sin()));
                let segments = 120;
                let mut circle = PathBuilder::stroke(px(stroke));
                for i in 0..=segments {
                    let angle = i as f32 / segments as f32 * std::f32::consts::TAU;
                    if i == 0 { circle.move_to(at(angle)) } else { circle.line_to(at(angle)) }
                }
                if let Ok(path) = circle.build() {
                    window.paint_path(path, track);
                }
                if fraction > 0.002 {
                    let start = -std::f32::consts::FRAC_PI_2;
                    let steps = ((segments as f32 * fraction).ceil() as usize).max(2);
                    let mut arc = PathBuilder::stroke(px(stroke));
                    for i in 0..=steps {
                        let angle = start + i as f32 / steps as f32 * fraction * std::f32::consts::TAU;
                        if i == 0 { arc.move_to(at(angle)) } else { arc.line_to(at(angle)) }
                    }
                    if let Ok(path) = arc.build() {
                        window.paint_path(path, color);
                    }
                    for angle in [start, start + fraction * std::f32::consts::TAU].into_iter().filter(|_| caps) {
                        let c = at(angle);
                        let half = px(stroke / 2.);
                        window.paint_quad(
                            fill(Bounds::new(point(c.x - half, c.y - half), size(px(stroke), px(stroke))), color).corner_radii(half),
                        );
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div().relative().flex_none().size(px(self.diameter)).flex().items_center().justify_center().child(dial).children(self.children)
    }
}

/// A bar's or meter's empty track: the text colour a quarter of the way
/// over the surface, lifted where needed to 2.2:1 against it, so an empty
/// bar still shows its extent in every theme.
fn track_color(c: &crate::theme::Colors) -> Hsla {
    crate::tint::lift_to_contrast(crate::mix(c.surface, c.foreground, 0.25), c.surface, 2.2)
}

/// A measurement with its uncertainty on a 0–1 scale: a thin track, the
/// range from the low end to the high end as a band, the estimate as a dot,
/// and marks for the bars it is judged against (a pass bar, a mastery bar),
/// labelled underneath. Learn draws a skill's estimate with it.
#[derive(IntoElement)]
pub struct RangeMeter {
    estimate: f32,
    low: f32,
    high: f32,
    marks: Vec<(f32, SharedString)>,
    tone: Tone,
    height: Pixels,
    labels: bool,
    style: StyleRefinement,
}

impl RangeMeter {
    /// The estimate and its range (each from 0 to 1, clamped; the range
    /// put in order).
    pub fn new(estimate: f32, low: f32, high: f32) -> RangeMeter {
        let clamp = |v: f32| if v.is_nan() { 0. } else { v.clamp(0., 1.) };
        let (low, high) = (clamp(low.min(high)), clamp(high.max(low)));
        RangeMeter {
            estimate: clamp(estimate),
            low,
            high,
            marks: Vec::new(),
            tone: Tone::Accent,
            height: px(4.),
            labels: false,
            style: StyleRefinement::default(),
        }
    }

    /// A bar the measurement is judged against, at `value`, named `label`.
    pub fn mark(mut self, value: f32, label: impl Into<SharedString>) -> RangeMeter {
        self.marks.push((value.clamp(0., 1.), label.into()));
        self
    }

    pub fn tone(mut self, tone: Tone) -> RangeMeter {
        self.tone = tone;
        self
    }

    /// The track's thickness (4 px by default).
    pub fn height(mut self, height: Pixels) -> RangeMeter {
        self.height = height;
        self
    }

    /// The marks' labels under the track.
    pub fn labels(mut self, labels: bool) -> RangeMeter {
        self.labels = labels;
        self
    }
}

impl Styled for RangeMeter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for RangeMeter {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let fill = self.tone.solid(c).0;
        let track = f32::from(self.height);
        let dot = (track * 2. + 2.).max(8.);
        let lane = dot.max(track + 8.);
        let middle = (lane - track) / 2.;
        let mut meter = div()
            .relative()
            .w_full()
            .h(px(lane))
            .child(div().absolute().left_0().right_0().top(px(middle)).h(px(track)).rounded_full().bg(track_color(c)))
            .child(
                div()
                    .absolute()
                    .top(px(middle))
                    .left(relative(self.low))
                    .w(relative((self.high - self.low).max(0.004)))
                    .h(px(track))
                    .rounded_full()
                    .bg(fill.opacity(0.55)),
            );
        // The marks reach 3 px past the lane at both ends, over the band; the
        // estimate's dot sits on top with a ring of the surface around it, so
        // a mark it lands on still shows above and below it.
        for (value, _) in &self.marks {
            meter = meter.child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .left(relative(*value))
                    .ml(px(-0.75))
                    .w(px(1.5))
                    .h(px(lane + 6.))
                    .rounded_full()
                    .bg(c.foreground.opacity(0.6)),
            );
        }
        let ring = px(2.);
        meter = meter.child(
            div()
                .absolute()
                .top(px((lane - dot) / 2.) - ring)
                .left(relative(self.estimate))
                .ml(px(-dot / 2.) - ring)
                .size(px(dot) + ring * 2.)
                .rounded_full()
                .border(ring)
                .border_color(c.surface)
                .bg(fill),
        );
        let labels = (self.labels && !self.marks.is_empty()).then(|| {
            let mut row = div().relative().w_full().h(px(15.));
            for (value, label) in &self.marks {
                row = row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(relative(*value))
                        .ml(px(-40.))
                        .w(px(80.))
                        .flex()
                        .justify_center()
                        .text_style(crate::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child(label.clone()),
                );
            }
            row
        });
        let root = div().w_full().flex().flex_col().pt(px(3.)).gap(px(6.)).child(meter).children(labels);
        gpui_kit::base::StyledExt::refine_style(root, &self.style)
    }
}

/// Where one step of a sequence stands, as a 16 px mark (a course's skills,
/// a unit's steps): Learn's course page and its unit popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Not begun: an empty ring.
    #[default]
    ToDo,
    /// The one being worked on: a ring and a dot in the accent.
    Now,
    /// Begun and not finished, or due: a ring half filled, in the warning tone.
    Partly,
    /// Finished: a filled circle with a check, in the success tone.
    Done,
    /// Credited without being done here (a placement): a ring with a check.
    Credited,
}

/// A [`Step`]'s mark.
#[derive(IntoElement)]
pub struct StepMark {
    step: Step,
}

impl StepMark {
    pub fn new(step: Step) -> StepMark {
        StepMark { step }
    }
}

impl RenderOnce for StepMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let size = px(16.);
        let ring = |color: Hsla| {
            div().flex_none().size(size).rounded_full().border(px(1.5)).border_color(color).flex().items_center().justify_center()
        };
        let check = |color: Hsla| crate::Icon::new("check").size(crate::IconSize::Xs).color(color);
        match self.step {
            Step::ToDo => ring(c.muted_foreground.opacity(0.6)),
            Step::Now => ring(c.accent).child(div().size(px(8.)).rounded_full().bg(c.accent)),
            // The left half filled, clipped to the circle (docs/design-system.md, Corners and shadows).
            Step::Partly => div()
                .relative()
                .flex_none()
                .size(size)
                .rounded_clip(px(8.))
                .border(px(1.5))
                .border_color(c.warning)
                .child(div().absolute().left_0().top_0().bottom_0().w(px(8.)).bg(c.warning)),
            Step::Done => {
                div().flex_none().size(size).rounded_full().bg(c.success).flex().items_center().justify_center().child(check(c.background))
            }
            // Credited: the done check without the fill, on a fainter ring.
            Step::Credited => ring(c.success.opacity(0.9)).bg(c.success.opacity(0.18)).child(check(c.success)),
        }
    }
}
