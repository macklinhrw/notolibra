//! Determinate progress: a bar for a known fraction (imports, downloads).

use gpui_kit::*;

use crate::components::badge::Tone;

#[derive(IntoElement)]
pub struct Progress {
    value: f32,
    tone: Tone,
    height: Pixels,
    style: StyleRefinement,
}

impl Progress {
    /// `value` from 0 to 1 (clamped).
    pub fn new(value: f32) -> Progress {
        Progress { value: if value.is_nan() { 0. } else { value.clamp(0., 1.) }, tone: Tone::Accent, height: px(4.), style: StyleRefinement::default() }
    }

    pub fn tone(mut self, tone: Tone) -> Progress {
        self.tone = tone;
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
        let fill = self.tone.solid(c).0;
        let bar = div()
            .w_full()
            .h(self.height)
            .rounded_full()
            .overflow_hidden()
            .bg(c.foreground.opacity(0.1))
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
        ProgressRing { value: if value.is_nan() { 0. } else { value.clamp(0., 1.) }, diameter, stroke: 4., inset: 2., color: None, track: None, round_caps: true, children: Vec::new() }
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
        let (color, track) = (self.color.unwrap_or(c.accent), self.track.unwrap_or(c.foreground.opacity(0.1)));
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
                        window.paint_quad(fill(Bounds::new(point(c.x - half, c.y - half), size(px(stroke), px(stroke))), color).corner_radii(half));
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
