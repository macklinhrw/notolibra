//! Pieces the Organize applets share, drawn as `src/tasks/tasks.css`,
//! `controls.tsx` and `TaskText.tsx` draw them: the theme roles, the
//! priority-coloured checkbox, task titles' inline Markdown, date chips,
//! buttons, and popover surfaces.

use crate::icons;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::palette::Var;
use organize::format::{DayTone, day_label, day_tone, duration_label, time_label};
use organize::text::{Span, spans};
use std::rc::Rc;

/// `-apple-system`, the UI font.
pub const UI_FONT: &str = ".SystemUIFont";

/// The theme roles the applets draw with (CSS variable names).
#[derive(Clone, Copy)]
pub struct Pal {
    pub window: Hsla,
    pub sidebar: Hsla,
    pub pane: Hsla,
    pub note_surface: Hsla,
    pub hover: Hsla,
    pub hover_text: Hsla,
    pub border: Hsla,
    pub control_border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub note_link: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub green: Hsla,
    pub list_hover: Hsla,
    pub list_hover_text: Hsla,
    pub tool_active: Hsla,
    pub tool_active_text: Hsla,
    pub tool_hover: Hsla,
    pub drop_fill: Hsla,
    pub button: Hsla,
    pub button_hover: Hsla,
}

impl Pal {
    pub fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        Pal {
            window: c[Var::Window],
            sidebar: c[Var::Sidebar],
            pane: c[Var::Pane],
            note_surface: c[Var::NoteSurface],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            accent_ink: c[Var::AccentInk],
            note_link: c[Var::NoteLink],
            warning: c[Var::Warning],
            danger: c[Var::Danger],
            green: c[Var::Green],
            list_hover: c[Var::ListHover],
            list_hover_text: c[Var::ListHoverText],
            tool_active: c[Var::ToolActiveSurface],
            tool_active_text: c[Var::ToolActiveText],
            tool_hover: c[Var::ToolHover],
            drop_fill: c[Var::DropFill],
            button: c.button_background(),
            button_hover: c.button_hover(),
        }
    }

    /// `--task-p1` … `--task-p4`: Todoist's red, orange and blue, then muted.
    pub fn priority(&self, priority: u8) -> Hsla {
        match priority {
            1 => self.danger,
            2 => self.warning,
            3 => rgb(0x6d9ef2).into(),
            _ => self.muted,
        }
    }

    /// `--task-today`.
    pub fn today(&self) -> Hsla {
        self.green
    }
}

/// `color-mix(in srgb, a p%, b)`, premultiplied as CSS mixes.
pub fn mix(a: Hsla, p: f32, b: Hsla) -> Hsla {
    let (x, y) = (Rgba::from(a), Rgba::from(b));
    let alpha = x.a * p + y.a * (1. - p);
    if alpha <= 0. {
        return gpui_kit::transparent_black();
    }
    let channel = |u: f32, v: f32| (u * x.a * p + v * y.a * (1. - p)) / alpha;
    Rgba { r: channel(x.r, y.r), g: channel(x.g, y.g), b: channel(x.b, y.b), a: alpha }.into()
}

/// `color-mix(in srgb, a p%, transparent)`.
pub fn fade(a: Hsla, p: f32) -> Hsla {
    Hsla { a: a.a * p, ..a }
}

/// `.task-check`: the priority-coloured circle that completes a task.
/// `size` is 18 (rows), 16 (lists), 14 (calendar) or 13 (card lines).
pub fn checkbox(id: impl Into<ElementId>, checked: bool, priority: u8, size: f32, pal: Pal) -> Stateful<Div> {
    let color = pal.priority(priority);
    let check = if size >= 18. { 12. } else if size >= 16. { 11. } else if size >= 14. { 9. } else { 8. };
    let border = if size >= 18. { 1.5 } else { 1.5 };
    div()
        .id(id)
        .flex_none()
        .size(px(size))
        .rounded_full()
        .border(px(border))
        .border_color(color)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(checked, |d| d.bg(color).child(icons::icon("check", check, pal.sidebar)))
        .when(!checked, |d| {
            d.bg(fade(color, 0.10)).group("task-check").hover(move |s| s.bg(fade(color, 0.18))).child(div().invisible().group_hover("task-check", |s| s.visible()).child(icons::icon("check", check, color)))
        })
}

/// A plain `button`: transparent, 6 px corners, the hover fill.
pub fn button(id: impl Into<ElementId>, pal: Pal) -> Stateful<Div> {
    div().id(id).flex().items_center().justify_center().gap(px(8.)).rounded(px(6.)).cursor_pointer().hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
}

/// `button.primary`.
pub fn primary(id: impl Into<ElementId>, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .rounded(px(6.))
        .bg(pal.button)
        .text_color(pal.accent_ink)
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |s| s.bg(pal.button_hover))
}

/// `button.icon-button`: a muted icon in a square box.
pub fn icon_button(id: impl Into<ElementId>, icon: &str, size: f32, icon_size: f32, pal: Pal) -> Stateful<Div> {
    button(id, pal).flex_none().size(px(size)).child(icons::icon(icon, icon_size, pal.muted))
}

/// A tooltip with `text`.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

/// The popover surface (`PopoverContent`): `--pane` on a `--control-border`
/// ring, 8 px corners, `0 7px 24px #0005`.
pub fn popover(pal: Pal) -> Div {
    div()
        .bg(pal.pane)
        .border_1()
        .border_color(pal.control_border)
        .rounded(px(8.))
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.33), offset: point(px(0.), px(7.)), blur_radius: px(24.), spread_radius: px(0.), inset: false }])
        .text_color(pal.text)
        .font_family(UI_FONT)
        .text_size(px(13.))
        .line_height(relative(1.5))
        .occlude()
}

/// A menu row (`.task-menu button`): 16 px muted icon, 6×8 padding.
pub fn menu_row(id: impl Into<ElementId>, icon: Option<&str>, label: impl Into<SharedString>, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(8.))
        .py(px(6.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_text))
        .when_some(icon, |d, icon| d.child(icons::icon(icon, 16., pal.muted)))
        .child(div().flex_1().child(label.into()))
}

/// A task title's parts as styled text (`TaskText`): links in the link
/// colour, tags in the accent, code, emphasis and marks. Returns the text
/// shown, its highlights, and the clickable ranges with what they open.
pub struct TitleText {
    pub text: SharedString,
    pub highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    /// (range, target): `tag:<name>` for a tag, else a link target.
    pub links: Vec<(std::ops::Range<usize>, String)>,
}

pub fn title_text(title: &str, pal: Pal) -> TitleText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut links = Vec::new();
    for span in spans(title) {
        let start = text.len();
        let (shown, style, link) = match &span {
            Span::Text(t) => (t.clone(), None, None),
            Span::Code(t) => (t.clone(), Some(HighlightStyle { background_color: Some(pal.hover), ..Default::default() }), None),
            Span::Wiki { target, label } => (label.clone(), Some(HighlightStyle { color: Some(pal.note_link), ..Default::default() }), Some(format!("wiki:{target}"))),
            Span::Link { href, label } => (label.clone(), Some(HighlightStyle { color: Some(pal.note_link), ..Default::default() }), Some(href.clone())),
            Span::Tag(tag) => (format!("#{tag}"), Some(HighlightStyle { color: Some(pal.accent), ..Default::default() }), Some(format!("tag:{tag}"))),
            Span::Strong(t) => (t.clone(), Some(HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() }), None),
            Span::Em(t) => (t.clone(), Some(HighlightStyle { font_style: Some(FontStyle::Italic), ..Default::default() }), None),
            Span::Strike(t) => (t.clone(), Some(HighlightStyle { strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..Default::default() }), None),
            Span::Mark(t) => (t.clone(), Some(HighlightStyle { background_color: Some(fade(pal.warning, 0.3)), ..Default::default() }), None),
        };
        text.push_str(&shown);
        let range = start..text.len();
        if let Some(style) = style {
            highlights.push((range.clone(), style));
        }
        if let Some(link) = link {
            links.push((range, link));
        }
    }
    TitleText { text: text.into(), highlights, links }
}

/// A title as text; clicking a link or tag calls `on_link` with its target.
pub type OnLink = Rc<dyn Fn(&str, Modifiers, &mut Window, &mut App)>;

pub fn task_text(id: impl Into<ElementId>, title: &str, pal: Pal, on_link: Option<OnLink>) -> AnyElement {
    let parts = title_text(title, pal);
    let styled = StyledText::new(parts.text.clone()).with_highlights(parts.highlights);
    match on_link {
        Some(on_link) if !parts.links.is_empty() => {
            let ranges: Vec<std::ops::Range<usize>> = parts.links.iter().map(|(r, _)| r.clone()).collect();
            let targets: Vec<String> = parts.links.iter().map(|(_, t)| t.clone()).collect();
            InteractiveText::new(id, styled)
                .on_click(ranges, move |index, window, cx| {
                    let modifiers = window.modifiers();
                    on_link(&targets[index], modifiers, window, cx);
                    cx.stop_propagation();
                })
                .into_any_element()
        }
        _ => styled.into_any_element(),
    }
}

/// When a task is planned (`Schedule`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    pub date: Option<String>,
    pub time: Option<String>,
    pub duration: Option<u32>,
    pub recurrence: Option<String>,
}

/// `DateChip`: the day (Today, Tomorrow, a weekday, a date) in its tone,
/// with the time, and the length when not compact.
pub fn date_chip(value: &Schedule, today: &str, compact: bool, pal: Pal) -> Option<Div> {
    let date = value.date.as_ref()?;
    // A timed task whose day has passed is a missed block, not overdue.
    let tone = if value.time.is_some() && value.recurrence.is_none() && date.as_str() < today { DayTone::Past } else { day_tone(date, today) };
    let color = match tone {
        DayTone::Overdue => pal.danger,
        DayTone::Today => pal.today(),
        DayTone::Tomorrow => pal.warning,
        DayTone::Week => mix(pal.accent, 0.8, pal.text),
        DayTone::Later | DayTone::Past => pal.muted,
    };
    let mut label = day_label(date, today);
    if let Some(time) = &value.time {
        label.push(' ');
        label.push_str(&time_label(time));
    }
    if !compact && let Some(duration) = value.duration {
        label.push_str(&format!(" · {}", duration_label(duration)));
    }
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .whitespace_nowrap()
            .text_color(color)
            .child(icons::icon(if value.recurrence.is_some() { "repeat" } else { "calendar-days" }, 13., color))
            .child(label),
    )
}

/// `priorityNames`.
pub fn priority_name(priority: u8) -> &'static str {
    match priority {
        1 => "Priority 1",
        2 => "Priority 2",
        3 => "Priority 3",
        _ => "Priority 4",
    }
}

/// `.task-flag`: a flag in the priority's colour, filled for p1–p3.
pub fn flag(priority: u8, size: f32, pal: Pal) -> Svg {
    // `.task-flag.priority-N { fill }`: priorities 1 to 3 are filled.
    if priority < 4 { svg().path(icons::filled_path("flag")).size(px(size)).flex_none().text_color(pal.priority(priority)) } else { icons::icon("flag", size, pal.priority(priority)) }
}

/// Measures an element's bounds each frame into `cell` (for anchoring
/// popovers and gestures).
pub fn measure(cell: Rc<std::cell::Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// Opens a popover anchored at `at` (window coordinates), drawn above
/// everything (deferred), closing on a press outside.
pub fn anchored_popover(at: Point<Pixels>, content: impl IntoElement, on_close: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(div().on_mouse_down_out(move |_, window, cx| on_close(window, cx)).child(content)),
    )
    .with_priority(2)
}

/// A ring: the track, and an arc from the top, clockwise, over `fraction`
/// of the circle, with round ends (the dials' SVG circles with a dash
/// offset). `inset` is the circle's distance from the box's edge.
pub fn ring(diameter: f32, inset: f32, stroke: f32, fraction: f32, track: Hsla, color: Hsla) -> impl IntoElement {
    ring_with(diameter, inset, stroke, fraction, track, color, true)
}

/// A ring with square ends (the floating timer's conic gradient).
pub fn flat_ring(diameter: f32, inset: f32, stroke: f32, fraction: f32, track: Hsla, color: Hsla) -> impl IntoElement {
    ring_with(diameter, inset, stroke, fraction, track, color, false)
}

fn ring_with(diameter: f32, inset: f32, stroke: f32, fraction: f32, track: Hsla, color: Hsla, caps: bool) -> impl IntoElement {
    canvas(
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
            let fraction = fraction.clamp(0., 1.);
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
                // Round ends (`stroke-linecap: round`).
                for angle in [start, start + fraction * std::f32::consts::TAU].into_iter().filter(|_| caps) {
                    let c = at(angle);
                    let half = px(stroke / 2.);
                    window.paint_quad(fill(Bounds::new(point(c.x - half, c.y - half), size(px(stroke), px(stroke))), color).corner_radii(half));
                }
            }
        },
    )
    .size(px(diameter))
    .flex_none()
}

/// `font-variant-numeric: tabular-nums`, for clocks that tick.
pub fn tabular() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}
