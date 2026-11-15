//! The pieces every Schedule screen is built from (docs/tasks.md → Every
//! screen in one design, November 5, 2026), first drawn for Today:
//!
//! - label colours ([`label_color`]): the theme's roles, one per label; a
//!   one-off with no label is neutral, never coloured by its priority;
//! - the one-line task row ([`task_line`]): priority ring, label dot and
//!   title, then time, length, its block ([`block_chip`]) or a dashed
//!   **Not placed** ([`not_placed`]), and its project, muted on the right;
//! - block cards' fills ([`BlockTone`], [`block_fill`]): tinted by label,
//!   stronger when current, dashed when empty or a proposal's old place,
//!   dimmed when done;
//! - day headers with a bar of planned hours by label ([`day_header`],
//!   [`label_bar`]);
//! - the right panel's frame and sections ([`panel`], [`panel_section`]),
//!   its time-by-label rows ([`label_time_rows`]) and its draggable task
//!   cards ([`drag_card`]).

use ::ui::StyledExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::blocks::{self, LabelTime};
use organize::document::TaskEntry;
use organize::index::TaskIndex;
use organize::task::display_title;

/// The right panel's width.
pub const PANEL_WIDTH: f32 = 300.;

/// A label's colour: one of the theme's roles, the same every time.
pub fn label_color(label: &str, pal: &::ui::Colors) -> Hsla {
    if label == blocks::NO_LABEL {
        return pal.muted_foreground;
    }
    match blocks::label_slot(label) {
        0 => pal.accent,
        1 => pal.link,
        2 => pal.warning,
        3 => pal.success,
        _ => pal.muted_foreground,
    }
}

/// A task's colour: its first label's, else neutral.
pub fn task_color(task: &TaskEntry, pal: &::ui::Colors) -> Option<Hsla> {
    task.labels.first().map(|l| label_color(l, pal))
}

/// "3:20" on a 12-hour clock.
pub fn clock(minutes: i64) -> String {
    let (h, m) = (minutes.rem_euclid(24 * 60) / 60, minutes.rem_euclid(60));
    format!("{}:{m:02}", if h % 12 == 0 { 12 } else { h % 12 })
}

/// "3:20 – 4:20".
pub fn range(start: i64, end: i64) -> String {
    format!("{} – {}", clock(start), clock(end))
}

/// "45 m", "1 h 15 m".
pub fn minutes_label(minutes: i64) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("{m} m"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} m"),
    }
}

/// Whole hours for headers ("62 h", "4 h 30 m" under ten hours).
pub fn hours_label(minutes: u32) -> String {
    if minutes >= 600 { format!("{} h", (minutes + 30) / 60) } else { minutes_label(minutes as i64) }
}

/// A label's small square.
pub fn label_dot(color: Hsla) -> Div {
    div().size(px(8.)).rounded(px(3.)).flex_none().bg(color)
}

/// A day's planned time as a bar split by label.
pub fn label_bar(labels: &[LabelTime], pal: &::ui::Colors) -> ::ui::SegmentBar {
    ::ui::SegmentBar::new().parts(labels.iter().map(|l| (l.planned as f32, label_color(&l.label, pal))))
}

/// How a block card reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockTone {
    /// Coming, with work in it (or a timed one-off).
    Normal,
    /// Under way now.
    Current,
    /// Nothing placed: dashed, no fill.
    Empty,
    /// Over, or checked off: dimmed.
    Done,
}

/// A block card's fill, edge, whether the edge is dashed, and its opacity:
/// tinted by `color` (a label's), neutral without one.
pub fn block_fill(tone: BlockTone, color: Option<Hsla>, pal: &::ui::Colors) -> (Hsla, Hsla, bool, f32) {
    let Some(color) = color else {
        let (fill, edge) = (::ui::mix(pal.document, pal.foreground, 0.06), pal.input);
        return match tone {
            BlockTone::Empty => (pal.document.opacity(0.), edge, true, 1.),
            BlockTone::Done => (fill, pal.border, false, 0.62),
            BlockTone::Current => (::ui::mix(pal.document, pal.warning, 0.12), pal.warning, false, 1.),
            BlockTone::Normal => (fill, edge, false, 1.),
        };
    };
    match tone {
        BlockTone::Normal => (::ui::mix(pal.document, color, 0.12), ::ui::mix(pal.document, color, 0.38), false, 1.),
        BlockTone::Current => (::ui::mix(pal.document, color, 0.18), pal.warning, false, 1.),
        BlockTone::Empty => (pal.document.opacity(0.), ::ui::mix(pal.document, color, 0.5), true, 1.),
        BlockTone::Done => (::ui::mix(pal.document, color, 0.08), ::ui::mix(pal.document, color, 0.22), false, 0.62),
    }
}

/// The name of the block a task is placed in: "Work block 3", with its
/// weekday when it isn't `today`.
pub fn block_name(task: &TaskEntry, index: &TaskIndex, today: &str) -> Option<String> {
    let slot = task.block.as_ref()?;
    let name = index.by_id.get(&slot.routine).map(|r| display_title(&r.title)).unwrap_or_else(|| "a block".into());
    Some(if slot.day == today { name } else { format!("{name} · {}", organize::format::short_weekday(&slot.day)) })
}

/// Whether a task shows **Not placed**: an open one-off without a time or
/// a block, at the top of its note, with a date or an estimate.
pub fn shows_not_placed(task: &TaskEntry) -> bool {
    !task.completed
        && task.recurrence.is_none()
        && task.time.is_none()
        && task.block.is_none()
        && task.parent.is_none()
        && (task.date.is_some() || task.duration.is_some())
}

/// A small edged chip naming a block.
pub fn block_chip(text: impl Into<SharedString>, pal: &::ui::Colors) -> Div {
    div()
        .flex_none()
        .max_w(px(170.))
        .truncate()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
        .bg(::ui::mix(pal.document, pal.foreground, 0.05))
        .border_1()
        .border_color(pal.input)
        .text_size(px(11.5))
        .text_color(pal.foreground)
        .child(text.into())
}

/// The dashed chip for a task in no block.
pub fn not_placed(pal: &::ui::Colors) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
        .border_1()
        .border_dashed()
        .border_color(pal.input)
        .text_size(px(11.5))
        .text_color(pal.muted_foreground)
        .child("Not placed")
}

/// What a task row shows on its right, in order.
#[derive(Clone, Debug, Default)]
pub struct RowMeta {
    /// A day or time in its tone ("Wed" overdue in red, "7:30 – 9:30").
    pub when: Option<(String, Hsla)>,
    /// Its estimate ("45 m").
    pub length: Option<String>,
    /// Sub-tasks done of all ("1/3").
    pub subtasks: Option<String>,
    /// Its block, or `Some(None)` for Not placed.
    pub block: Option<Option<String>>,
    /// Its project, last and muted.
    pub project: Option<String>,
}

/// The one-line task row: `check` (the priority ring), the label dot, the
/// title, then [`RowMeta`] on the right.
pub fn task_line(
    id: impl Into<ElementId>,
    check: AnyElement,
    dot: Option<Hsla>,
    title: AnyElement,
    meta: RowMeta,
    done: bool,
    pal: &::ui::Colors,
) -> Stateful<Div> {
    let muted = pal.muted_foreground;
    let mut right: Vec<AnyElement> = Vec::new();
    if let Some(subtasks) = meta.subtasks {
        right.push(
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .child(::ui::Icon::new("git-branch").size_px(px(12.)).color(muted))
                .child(subtasks)
                .into_any_element(),
        );
    }
    if let Some(length) = meta.length {
        right.push(div().whitespace_nowrap().child(length).into_any_element());
    }
    if let Some((when, color)) = meta.when {
        right.push(div().whitespace_nowrap().text_color(color).child(when).into_any_element());
    }
    match meta.block {
        Some(Some(name)) => right.push(block_chip(name, pal).into_any_element()),
        Some(None) => right.push(not_placed(pal).into_any_element()),
        None => {}
    }
    if let Some(project) = meta.project {
        right.push(div().max_w(px(140.)).truncate().child(project).into_any_element());
    }
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .min_h(px(34.))
        .px(px(8.))
        .rounded(px(6.))
        .child(check)
        .child(dot.map_or_else(|| label_dot(pal.muted_foreground.opacity(0.)), label_dot))
        .child(div().flex_1().min_w_0().truncate().text_size(px(13.5)).when(done, |d| d.text_color(muted).line_through()).child(title))
        .child(div().flex_none().flex().items_center().gap(px(10.)).text_size(px(12.)).text_color(muted).children(right))
}

/// A day's heading: its name, a muted line, and on the right a bar of its
/// planned time by label with a figure ("3 h 40 m left").
pub fn day_header(
    title: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    bar: Option<::ui::SegmentBar>,
    figure: impl Into<SharedString>,
    pal: &::ui::Colors,
) -> Div {
    let figure: SharedString = figure.into();
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .pt(px(18.))
        .pb(px(6.))
        .child(div().flex_none().text_size(px(15.)).font_weight(FontWeight::BOLD).child(title.into()))
        .child(div().min_w_0().truncate().text_size(px(12.5)).text_color(pal.muted_foreground).child(sub.into()))
        .child(div().flex_1())
        .children(bar.map(|bar| div().flex_none().w(px(120.)).child(bar)))
        .when(!figure.is_empty(), |d| {
            d.child(div().flex_none().text_size(px(12.)).tabular_nums().text_color(pal.muted_foreground).child(figure))
        })
}

/// The right panel's frame: a sunken column with its sections.
pub fn panel(id: impl Into<ElementId>, pal: &::ui::Colors) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(PANEL_WIDTH))
        .flex_none()
        .h_full()
        .min_h_0()
        .border_l_1()
        .border_color(pal.border)
        .bg(pal.surface_sunken)
        .overflow_y_scroll()
}

/// A panel section: a heading with a muted note on its right, then `body`.
pub fn panel_section(title: impl Into<SharedString>, right: impl Into<SharedString>, body: impl IntoElement, pal: &::ui::Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .mb(px(9.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted_foreground)
                .child(title.into())
                .child(div().flex_1())
                .child(div().font_weight(FontWeight::NORMAL).text_color(pal.muted_foreground.opacity(0.8)).child(right.into())),
        )
        .child(body)
}

/// Each label's time as "work · 14 h of 27 h" over a bar of done of planned.
pub fn label_time_rows(times: &[LabelTime], pal: &::ui::Colors) -> Div {
    div().flex().flex_col().gap(px(9.)).children(times.iter().map(|t| {
        let color = label_color(&t.label, pal);
        let full = t.done >= t.planned && t.planned > 0;
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .child(label_dot(color))
                    .child(div().min_w_0().truncate().child(t.label.clone()))
                    .child(div().flex_1())
                    .child(div().flex_none().text_size(px(12.)).tabular_nums().text_color(pal.muted_foreground).child(format!(
                        "{} of {}{}",
                        if t.done == 0 { "0".to_owned() } else { hours_label(t.done) },
                        hours_label(t.planned),
                        if full { " ✓" } else { "" }
                    ))),
            )
            .child(
                div().mt(px(4.)).child(
                    ::ui::Progress::new(if t.planned == 0 { 0. } else { t.done as f32 / t.planned as f32 }).height(px(5.)).color(color),
                ),
            )
    }))
}

/// A task card to drag onto a block: grip, label dot, title, and a note on
/// the right in its colour ("due Wed", "30 m").
pub fn drag_card(
    id: impl Into<ElementId>,
    color: Option<Hsla>,
    title: impl Into<SharedString>,
    right: (String, Hsla),
    pal: &::ui::Colors,
) -> Stateful<Div> {
    let edge = pal.input;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(6.))
        .rounded(px(6.))
        .bg(pal.document)
        .border_1()
        .border_color(pal.border)
        .text_size(px(12.5))
        .cursor_grab()
        .hover(move |s| s.border_color(edge))
        .child(::ui::Icon::new("grip-vertical").size(::ui::IconSize::Sm).color(pal.muted_foreground))
        .child(label_dot(color.unwrap_or(pal.muted_foreground)))
        .child(div().flex_1().min_w_0().truncate().child(title.into()))
        .child(div().flex_none().text_size(px(11.5)).text_color(right.1).child(right.0))
}

/// A numbered badge for a proposal's row.
pub fn badge(number: usize, size: f32, pal: &::ui::Colors) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.6))
        .font_weight(FontWeight::BOLD)
        .bg(pal.accent)
        .text_color(pal.background)
        .child(number.to_string())
}
