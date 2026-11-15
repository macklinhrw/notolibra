//! Pieces the Organize applets share, drawn as `src/tasks/tasks.css`,
//! `controls.tsx` and `TaskText.tsx` draw them: the theme roles, the
//! priority-coloured checkbox, task titles' inline Markdown, date chips,
//! buttons, and popover surfaces.

use gpui_kit::*;

use organize::format::{DayTone, day_label, day_tone, duration_label, time_label};
use organize::text::{Span, spans};
use std::rc::Rc;

/// The task colours, from the theme's roles.
pub trait TaskColors {
    /// `--task-p1` … `--task-p4`: Todoist's red, orange and blue, then muted.
    fn priority(&self, priority: u8) -> Hsla;
    /// `--task-today`.
    fn today(&self) -> Hsla;
}

impl TaskColors for ::ui::Colors {
    fn priority(&self, priority: u8) -> Hsla {
        match priority {
            1 => self.danger,
            2 => self.warning,
            3 => self.info,
            _ => self.muted_foreground,
        }
    }

    fn today(&self) -> Hsla {
        self.success
    }
}

/// `.task-check`: the priority-coloured circle that completes a task.
/// `size` is 18 (rows), 16 (lists), 14 (calendar) or 13 (card lines).
pub fn checkbox(id: impl Into<ElementId>, checked: bool, priority: u8, size: f32, pal: ::ui::Colors) -> ::ui::Checkbox {
    ::ui::Checkbox::new(id).round().color(pal.priority(priority)).box_size(px(size)).checked(checked)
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

pub fn title_text(title: &str, pal: ::ui::Colors) -> TitleText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut links = Vec::new();
    for span in spans(title) {
        let start = text.len();
        let (shown, style, link) = match &span {
            Span::Text(t) => (t.clone(), None, None),
            Span::Code(t) => (t.clone(), Some(HighlightStyle { background_color: Some(pal.hover), ..Default::default() }), None),
            Span::Wiki { target, label } => (
                label.clone(),
                Some(HighlightStyle { color: Some(pal.document_link), ..Default::default() }),
                Some(format!("wiki:{target}")),
            ),
            Span::Link { href, label } => {
                (label.clone(), Some(HighlightStyle { color: Some(pal.document_link), ..Default::default() }), Some(href.clone()))
            }
            Span::Tag(tag) => {
                (format!("#{tag}"), Some(HighlightStyle { color: Some(pal.accent), ..Default::default() }), Some(format!("tag:{tag}")))
            }
            Span::Strong(t) => (t.clone(), Some(HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() }), None),
            Span::Em(t) => (t.clone(), Some(HighlightStyle { font_style: Some(FontStyle::Italic), ..Default::default() }), None),
            Span::Strike(t) => (
                t.clone(),
                Some(HighlightStyle { strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..Default::default() }),
                None,
            ),
            Span::Mark(t) => {
                (t.clone(), Some(HighlightStyle { background_color: Some(pal.warning.opacity(0.3)), ..Default::default() }), None)
            }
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

pub fn task_text(id: impl Into<ElementId>, title: &str, pal: ::ui::Colors, on_link: Option<OnLink>) -> AnyElement {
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
pub fn date_chip(value: &Schedule, today: &str, compact: bool, pal: ::ui::Colors) -> Option<Div> {
    let date = value.date.as_ref()?;
    // A timed task whose day has passed is a missed block, not overdue.
    let tone =
        if value.time.is_some() && value.recurrence.is_none() && date.as_str() < today { DayTone::Past } else { day_tone(date, today) };
    let color = match tone {
        DayTone::Overdue => pal.danger,
        DayTone::Today => pal.today(),
        DayTone::Tomorrow => pal.warning,
        DayTone::Week => ::ui::mix(pal.foreground, pal.accent, 0.8),
        DayTone::Later | DayTone::Past => pal.muted_foreground,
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
            .child(::ui::Icon::new(if value.recurrence.is_some() { "repeat" } else { "calendar-days" }).size_px(px(13.)).color(color))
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
pub fn flag(priority: u8, size: f32, pal: ::ui::Colors) -> ::ui::Icon {
    // `.task-flag.priority-N { fill }`: priorities 1 to 3 are filled.
    let icon = if priority < 4 { ::ui::Icon::filled("flag") } else { ::ui::Icon::new("flag") };
    icon.size_px(px(size)).color(pal.priority(priority))
}
