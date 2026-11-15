//! Gallery pages for the components the app migration added: sliders,
//! steppers, text areas, choice tiles, swatches, calendars, toolbars,
//! disclosures, pagers, callouts, banners, choice rows, toasts, icon
//! tiles, popovers and theme scopes.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::story::*;
use super::{Gallery, readout};
use crate::components::*;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::theme::Colors;
use crate::tokens::{IconSize, Size, Type};

pub fn slider(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let value = gallery.demo.slider;
    let live = Slider::new("slider-live", value)
        .range(12., 24.)
        .step(1.)
        .w(px(240.))
        .on_change(cx.listener(|this, value: &f32, _, cx| {
            this.demo.slider = *value;
            cx.notify();
        }))
        .on_commit(cx.listener(|this, value: &f32, _, cx| this.act(&format!("Font size {value}"), cx)));
    let states = specimen(cx)
        .child(row("Rest", [Slider::new("sl-r", 40.).range(0., 100.).into_any_element()], cx))
        .child(row("Hover", [Slider::new("sl-h", 40.).range(0., 100.).force_state(Some(Interaction::Hover)).into_any_element()], cx))
        .child(row("Dragging", [Slider::new("sl-p", 40.).range(0., 100.).force_state(Some(Interaction::Pressed)).into_any_element()], cx))
        .child(row("Focus", [Slider::new("sl-f", 40.).range(0., 100.).force_state(Some(Interaction::FocusVisible)).into_any_element()], cx))
        .child(row("Disabled", [Slider::new("sl-d", 30.).range(0., 100.).disabled(true).into_any_element()], cx))
        .child(row("Minimum", [Slider::new("sl-min", 0.).range(0., 100.).into_any_element()], cx))
        .child(row("Maximum", [Slider::new("sl-max", 100.).range(0., 100.).into_any_element()], cx))
        .child(row("Fluid", [div().w(px(520.)).child(Slider::new("sl-w", 70.).range(0., 100.).w_full()).into_any_element()], cx));
    page(cx)
        .child(page_header("Slider", "A value in a range, dragged or stepped with the arrow keys. `on_change` follows the drag; `on_commit` fires once it settles, for settings that save and edits that undo as one step.", "ui::Slider", cx))
        .child(section("Example", None, specimen(cx).child(row("Font size", [probe("slider-live", live).into_any_element(), caption(format!("{value} px"), cx).w(px(40.)).tabular_nums().into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Slider::new(\"font-size\", self.size).range(12., 24.).step(1.)\n    .on_change(cx.listener(|this, v: &f32, _, cx| this.preview(*v, cx)))\n    .on_commit(cx.listener(|this, v: &f32, _, cx| this.save(*v, cx)))", cx), cx))
}

pub fn stepper(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    const LEVELS: [&str; 5] = ["None", "½ line", "1 line", "1½ lines", "2 lines"];
    let at = gallery.demo.stepper;
    let live = Stepper::new("stepper-live", LEVELS[at])
        .w(px(160.))
        .when(at > 0, |s| {
            s.on_decrement(cx.listener(|this, _, _, cx| {
                this.demo.stepper -= 1;
                this.act(&format!("Spacing: {}", LEVELS[this.demo.stepper]), cx);
            }))
        })
        .when(at + 1 < LEVELS.len(), |s| {
            s.on_increment(cx.listener(|this, _, _, cx| {
                this.demo.stepper += 1;
                this.act(&format!("Spacing: {}", LEVELS[this.demo.stepper]), cx);
            }))
        });
    let ends = Stepper::new("stepper-ends", "18px")
        .ends(
            div().w(px(16.)).flex().justify_center().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child("A"),
            div().w(px(16.)).flex().justify_center().text_size(px(17.)).font_weight(FontWeight::MEDIUM).child("A"),
        )
        .on_decrement(|_, _, _| {})
        .on_increment(|_, _, _| {})
        .w(px(160.));
    let none = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
    let states = specimen(cx)
        .child(row("Rest", [Stepper::new("st-rest", "1 line").on_decrement(none).on_increment(none).w(px(160.)).into_any_element()], cx))
        .child(row(
            "Hover",
            [Stepper::new("st-hover", "1 line")
                .on_decrement(none)
                .on_increment(none)
                .force_state(Some((1, Interaction::Hover)))
                .w(px(160.))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Pressed",
            [Stepper::new("st-pressed", "1 line")
                .on_decrement(none)
                .on_increment(none)
                .force_state(Some((1, Interaction::Pressed)))
                .w(px(160.))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Focus",
            [Stepper::new("st-focus", "1 line")
                .on_decrement(none)
                .on_increment(none)
                .force_state(Some((1, Interaction::FocusVisible)))
                .w(px(160.))
                .into_any_element()],
            cx,
        ))
        .child(row("At the minimum", [Stepper::new("st-min", "None").on_increment(none).w(px(160.)).into_any_element()], cx))
        .child(row("At the maximum", [Stepper::new("st-max", "2 lines").on_decrement(none).w(px(160.)).into_any_element()], cx))
        .child(row(
            "Disabled",
            [Stepper::new("st-dis", "1 line").on_decrement(none).on_increment(none).disabled(true).w(px(160.)).into_any_element()],
            cx,
        ))
        .child(row(
            "Sizes",
            [
                Stepper::new("st-sm", "12").on_decrement(none).on_increment(none).with_size(Size::Sm).w(px(136.)).into_any_element(),
                Stepper::new("st-md", "12").on_decrement(none).on_increment(none).w(px(160.)).into_any_element(),
                Stepper::new("st-lg", "12").on_decrement(none).on_increment(none).with_size(Size::Lg).w(px(184.)).into_any_element(),
            ],
            cx,
        ));
    page(cx)
        .child(page_header("Stepper", "A value between − and + for settings that move in steps. A missing handler disables its end of the range.", "ui::Stepper", cx))
        .child(section("Example", None, specimen(cx).child(row("Spacing", [probe("stepper-live", live).into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Custom ends", Some("A small and a large “A” for text size."), specimen(cx).child(row("Text size", [ends.into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Stepper::new(\"size\", format!(\"{size}px\"))\n    .ends(small_a, large_a)\n    .on_decrement(cx.listener(..))   // omitted at the minimum\n    .on_increment(cx.listener(..))", cx), cx))
}

pub fn text_area(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let d = &gallery.demo;
    let area = |state: &Entity<gpui_kit::component::input::TextareaState>| TextArea::new(state).height(px(60.)).w(px(360.));
    let long = TextArea::new(&d.note_long).height(px(80.)).w(px(360.));
    let states = specimen(cx)
        .child(row("Placeholder", [area(&d.note_empty).into_any_element()], cx))
        .child(row("Hover", [area(&d.note).force_state(Some(Interaction::Hover)).into_any_element()], cx))
        .child(row("Focus", [area(&d.note).force_state(Some(Interaction::FocusVisible)).into_any_element()], cx))
        .child(row("Invalid", [area(&d.note).invalid(true).into_any_element()], cx))
        .child(row("Invalid, focus", [area(&d.note).invalid(true).force_state(Some(Interaction::FocusVisible)).into_any_element()], cx))
        .child(row("Disabled", [area(&d.note_disabled).disabled(true).into_any_element()], cx));
    page(cx)
        .child(page_header("Text area", "Several lines of text: a highlight's note, a description. The same frame as a text field.", "ui::TextArea", cx))
        .child(section("Example", None, specimen(cx).child(row("Note", [long.into_any_element()], cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("let note = cx.new(|cx| TextareaState::new(window, cx).placeholder(\"Add a note…\"));\nTextArea::new(&note).height(px(58.))", cx), cx))
}

pub fn choice_tile(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let c = *crate::colors(cx);
    let pages = [
        ("Match app", c.background, c.foreground),
        ("Paper", hsla(40. / 360., 0.2, 0.97, 1.), hsla(0., 0., 0.2, 1.)),
        ("Sepia", hsla(36. / 360., 0.45, 0.88, 1.), hsla(30. / 360., 0.3, 0.25, 1.)),
        ("Night", hsla(220. / 360., 0.25, 0.1, 1.), hsla(220. / 360., 0.15, 0.78, 1.)),
    ];
    // A page in miniature: its colour, a heading line and two text lines.
    let preview = move |bg: Hsla, ink: Hsla| {
        let line = move |w: f32, o: f32| div().h(px(2.)).w(px(w)).rounded_full().bg(ink.opacity(o));
        div()
            .w(px(44.))
            .h(px(32.))
            .rounded(crate::tokens::radius::MD)
            .bg(bg)
            .border_1()
            .border_color(c.foreground.opacity(0.34))
            .flex()
            .flex_col()
            .gap(px(3.))
            .p(px(6.))
            .child(line(18., 0.9))
            .child(line(30., 0.5))
            .child(line(24., 0.5))
    };
    let chosen = gallery.demo.tile;
    let tiles = div().flex().gap(px(8.)).w(px(360.)).children(pages.into_iter().enumerate().map(|(index, (label, bg, ink))| {
        ChoiceTile::new(("tile", index), label).preview(preview(bg, ink)).selected(chosen == index).on_click(cx.listener(
            move |this, _, _, cx| {
                this.demo.tile = index;
                this.act(&format!("Page: {label}"), cx);
            },
        ))
    }));
    let one = |id: &'static str, label: &'static str, selected: bool, state: Option<Interaction>, disabled: bool| {
        div()
            .w(px(84.))
            .flex()
            .child(
                ChoiceTile::new(id, label)
                    .preview(preview(pages[2].1, pages[2].2))
                    .selected(selected)
                    .force_state(state)
                    .disabled(disabled),
            )
            .into_any_element()
    };
    let states = specimen(cx)
        .child(row(
            "Not chosen",
            [
                one("ct-rest", "Rest", false, None, false),
                one("ct-hover", "Hover", false, Some(Interaction::Hover), false),
                one("ct-pressed", "Pressed", false, Some(Interaction::Pressed), false),
                one("ct-focus", "Focus", false, Some(Interaction::FocusVisible), false),
                one("ct-dis", "Disabled", false, None, true),
            ],
            cx,
        ))
        .child(row(
            "Chosen",
            [
                one("ct-on", "Rest", true, None, false),
                one("ct-on-focus", "Focus", true, Some(Interaction::FocusVisible), false),
                one("ct-on-dis", "Disabled", true, None, true),
            ],
            cx,
        ));
    page(cx)
        .child(page_header("Choice tile", "A radio choice shown as a card: a preview over its label, for choices people pick by look (page colours, typefaces, layouts).", "ui::ChoiceTile", cx))
        .child(section("Example", None, specimen(cx).child(row("Page colour", [probe("tiles", tiles).into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("ChoiceTile::new(\"theme-sepia\", \"Sepia\").preview(swatch).selected(sepia)\n    .on_click(cx.listener(|this, _, _, cx| this.set_theme(Sepia, cx)))", cx), cx))
}

pub fn swatch(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let colors = [
        ("Yellow", hsla(48. / 360., 0.9, 0.6, 1.)),
        ("Red", hsla(0., 0.7, 0.62, 1.)),
        ("Green", hsla(140. / 360., 0.45, 0.5, 1.)),
        ("Blue", hsla(215. / 360., 0.75, 0.6, 1.)),
        ("Purple", hsla(275. / 360., 0.6, 0.65, 1.)),
        ("Grey", hsla(0., 0., 0.35, 1.)),
    ];
    let chosen = gallery.demo.swatch;
    let row_of = div().flex().gap(px(2.)).children(colors.into_iter().enumerate().map(|(index, (name, color))| {
        Swatch::new(("swatch", index), color).tooltip(name).selected(chosen == index).on_click(cx.listener(move |this, _, _, cx| {
            this.demo.swatch = index;
            this.act(&format!("Colour: {name}"), cx);
        }))
    }));
    let blue = colors[3].1;
    let one = |id: &'static str, selected: bool, state: Option<Interaction>, disabled: bool| {
        Swatch::new(id, blue).selected(selected).force_state(state).disabled(disabled).into_any_element()
    };
    let states = specimen(cx)
        .child(row(
            "Not chosen",
            [
                one("sw-rest", false, None, false),
                one("sw-hover", false, Some(Interaction::Hover), false),
                one("sw-pressed", false, Some(Interaction::Pressed), false),
                one("sw-focus", false, Some(Interaction::FocusVisible), false),
                one("sw-dis", false, None, true),
            ],
            cx,
        ))
        .child(row(
            "Chosen",
            [
                one("sw-on", true, None, false),
                one("sw-on-hover", true, Some(Interaction::Hover), false),
                one("sw-on-pressed", true, Some(Interaction::Pressed), false),
                one("sw-on-focus", true, Some(Interaction::FocusVisible), false),
                one("sw-on-dis", true, None, true),
            ],
            cx,
        ))
        .child(row(
            "Light and dark",
            [
                Swatch::new("sw-light", colors[0].1).selected(true).into_any_element(),
                Swatch::new("sw-dark", colors[5].1).selected(true).into_any_element(),
            ],
            cx,
        ));
    page(cx)
        .child(page_header("Swatch", "A colour to choose, ringed when chosen: highlight colours, tag colours, ink.", "ui::Swatch", cx))
        .child(section("Example", None, specimen(cx).child(row("Highlight colour", [probe("swatches", row_of).into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", Some("Rest, hover, pressed, focus and disabled, then the same chosen."), states, cx))
        .child(section("Usage", None, code("Swatch::new(\"yellow\", yellow).tooltip(\"Yellow\").selected(current == Yellow)\n    .on_click(cx.listener(|this, _, _, cx| this.recolor(Yellow, cx)))", cx), cx))
}

/// The weekday (0 = Sunday) of the 1st of `month` (1–12) in `year`.
fn first_weekday(year: i32, month: u32) -> u32 {
    let (y, m) = if month < 3 { (year - 1, month + 12) } else { (year, month) };
    let k = y.rem_euclid(100);
    let j = y.div_euclid(100);
    let h = (1 + (13 * (m as i32 + 1)) / 5 + k + k / 4 + j / 4 + 5 * j).rem_euclid(7);
    ((h + 6) % 7) as u32
}

fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn calendar(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let offset = gallery.demo.month;
    let index = 2026 * 12 + 9 + offset;
    let (year, month) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    let lead = first_weekday(year, month);
    let count = days_in(year, month);
    let previous = days_in(if month == 1 { year - 1 } else { year }, if month == 1 { 12 } else { month - 1 });
    let chosen = gallery.demo.day;
    let cells: Vec<DayCell> = (0..42)
        .map(|i| {
            let n = i as i64 - lead as i64 + 1;
            let (label, outside) = if n < 1 {
                ((previous as i64 + n) as u32, true)
            } else if n > count as i64 {
                ((n - count as i64) as u32, true)
            } else {
                (n as u32, false)
            };
            DayCell {
                key: format!("{year}-{month}-{i}").into(),
                label: label.to_string().into(),
                outside,
                today: !outside && year == 2026 && month == 10 && label == 21,
                selected: !outside && chosen == Some((year, month, label)),
                marker: !outside && label % 9 == 0,
                ..Default::default()
            }
        })
        .collect();
    let grid =
        MonthGrid::new("calendar-days").weekdays(["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]).days(cells).cell_height(px(32.)).on_choose(
            cx.listener(move |this, i: &usize, _, cx| {
                let n = *i as i64 - lead as i64 + 1;
                if n >= 1 && n <= count as i64 {
                    this.demo.day = Some((year, month, n as u32));
                    this.act(&format!("{} {n}, {year}", MONTHS[month as usize - 1]), cx);
                }
            }),
        );
    let live = Calendar::new("calendar-live", format!("{} {year}", MONTHS[month as usize - 1]))
        .grid(grid)
        .on_month(cx.listener(|this, delta: &i32, _, cx| {
            this.demo.month += delta;
            cx.notify();
        }))
        .on_today(cx.listener(|this, _: &(), _, cx| {
            this.demo.month = 0;
            cx.notify();
        }))
        .w(px(252.));
    let day = |label: &str, f: fn(&mut DayCell)| {
        let mut cell = DayCell { key: format!("state-{label}").into(), label: "14".into(), ..Default::default() };
        f(&mut cell);
        cell
    };
    let strip = [
        ("Rest", day("rest", |_| {})),
        ("Hover", day("hover", |d| d.hovered = true)),
        ("Today", day("today", |d| d.today = true)),
        ("Chosen", day("chosen", |d| d.selected = true)),
        (
            "Chosen today",
            day("chosen-today", |d| {
                d.selected = true;
                d.today = true
            }),
        ),
        ("Marked", day("marker", |d| d.marker = true)),
        (
            "Marked today",
            day("marker-today", |d| {
                d.marker = true;
                d.today = true
            }),
        ),
        ("Focus", day("focus", |d| d.focused = true)),
        ("Outside", day("outside", |d| d.outside = true)),
        ("Off", day("disabled", |d| d.disabled = true)),
    ];
    // Each state in a cell of the calendar's own size (34 × 32).
    let c = *crate::colors(cx);
    let days = div().flex().gap(px(4.)).children(strip.into_iter().map(|(name, cell)| {
        div()
            .w(px(84.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(MonthGrid::new(SharedString::from(format!("calendar-state-{name}"))).days(vec![cell]).cell_height(px(32.)).w(px(34.)))
            .child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(name))
    }));
    page(cx)
        .child(page_header("Calendar", "A month's days under its name, with previous, next and Today. The caller computes the cells (its own week start, markers, past days); MonthGrid alone draws a month without the header.", "ui::Calendar · ui::MonthGrid", cx))
        .child(section("Example", None, specimen(cx).child(probe("calendar-live", div().flex().child(Card::new().p(px(12.)).child(live)))).child(readout(gallery, cx)), cx))
        .child(section("Day states", None, specimen(cx).child(days), cx))
        .child(section("Usage", None, code("Calendar::new(\"due\", month.title())\n    .grid(MonthGrid::new(\"due-days\").weekdays(initials).days(cells).round().on_choose(..))\n    .on_month(cx.listener(|this, delta: &i32, _, cx| ..))\n    .on_today(cx.listener(|this, _: &(), _, cx| ..))", cx), cx))
}

pub fn toolbar(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let bar = Toolbar::new()
        .bordered()
        .child(Button::new("tb-back").icon("arrow-left").quiet().small().tooltip("Back"))
        .child(Button::new("tb-forward").icon("arrow-right").quiet().small().tooltip("Forward"))
        .separator()
        .child(Segmented::new("tb-mode").segments(["Read", "Write"]).selected(gallery.demo.segment.min(1)).small().on_change(cx.listener(
            |this, i: &usize, _, cx| {
                this.demo.segment = *i;
                this.act(["Read", "Write"][*i], cx);
            },
        )))
        .separator()
        .child(Button::new("tb-bold").icon("bold").quiet().small().selected(true).tooltip("Bold"))
        .child(Button::new("tb-italic").icon("italic").quiet().small().tooltip("Italic"))
        .child(Button::new("tb-link").icon("link").quiet().small().tooltip("Link"))
        .spacer()
        .child(Button::new("tb-share").label("Share").icon("share").outline().small())
        .child(Button::new("tb-more").icon("ellipsis").quiet().small().tooltip("More"))
        .w_full();
    let state = |name: &str, state: Option<Interaction>, disabled: bool, selected: bool| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w(px(72.))
            .child(
                Button::new(SharedString::from(format!("tb-state-{name}")))
                    .icon("bold")
                    .quiet()
                    .small()
                    .force_state(state)
                    .disabled(disabled)
                    .selected(selected)
                    .tooltip("Bold"),
            )
            .child(super::story::caption(name.to_owned(), cx))
            .into_any_element()
    };
    let states = div().flex().gap(px(8.)).children([
        state("Rest", None, false, false),
        state("Hover", Some(Interaction::Hover), false, false),
        state("Pressed", Some(Interaction::Pressed), false, false),
        state("Focus", Some(Interaction::FocusVisible), false, false),
        state("On", None, false, true),
        state("Disabled", None, true, false),
    ]);
    let compact = Toolbar::new()
        .child(Button::new("tb2-undo").icon("undo-2").quiet().xsmall().tooltip("Undo"))
        .child(Button::new("tb2-redo").icon("redo-2").quiet().xsmall().tooltip("Redo"))
        .separator()
        .child(Button::new("tb2-h").icon("heading").quiet().xsmall().tooltip("Heading"))
        .child(Button::new("tb2-list").icon("list").quiet().xsmall().selected(true).tooltip("List"))
        .child(Button::new("tb2-code").icon("code").quiet().xsmall().tooltip("Code"))
        .with_size(Size::Xs);
    page(cx)
        .child(page_header("Toolbar", "A row of controls of one size, in groups split by rules, with a spacer pushing the rest to the end.", "ui::Toolbar", cx))
        .child(section("Example", Some("A pane's header: history, a mode, formatting toggles (Bold on), then actions at the end."), specimen(cx).child(probe("toolbar", bar)).child(readout(gallery, cx)), cx))
        .child(section("Toggle states", Some("A toolbar's icon buttons are quiet until hovered; a toggle that's on keeps the selected fill."), specimen(cx).child(states), cx))
        .child(section("Sizes", Some("Every control takes the toolbar's size: sm in pane headers, xs in dense editors."), specimen(cx).child(row("xs", [compact.into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Toolbar::new().bordered()\n    .child(Button::new(\"back\").icon(\"arrow-left\").quiet().small())\n    .separator()\n    .child(Segmented::new(\"mode\").segments([\"Read\", \"Write\"]).small())\n    .spacer()\n    .child(Button::new(\"more\").icon(\"ellipsis\").quiet().small())", cx), cx))
}

pub fn disclosure(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let open = gallery.demo.disclosure;
    let c = *crate::colors(cx);
    let live = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(Disclosure::new("disclosure-live", "Advanced options").detail("3").open(open).on_toggle(cx.listener(
            |this, open: &bool, _, cx| {
                this.demo.disclosure = *open;
                this.act(if *open { "Opened" } else { "Closed" }, cx);
            },
        )))
        .when(open, |d| {
            d.child(
                div()
                    .pl(px(20.))
                    .text_style(Type::Small)
                    .text_color(c.muted_foreground)
                    .child("Column width, line spacing and justification."),
            )
        });
    page(cx)
        .child(page_header("Disclosure", "A chevron and a label that show or hide what follows. `heading()` makes it a section's title (a page's Properties, Linked mentions).", "ui::Disclosure", cx))
        .child(section("Example", None, specimen(cx).child(probe("disclosure-live", live)).child(readout(gallery, cx)), cx))
        .child(section("States", None, specimen(cx)
            .child(row("Rest", [Disclosure::new("disc-rest", "Advanced options").detail("3").into_any_element()], cx))
            .child(row("Hover", [Disclosure::new("disc-hover", "Advanced options").detail("3").force_state(Some(Interaction::Hover)).into_any_element()], cx))
            .child(row("Focus", [Disclosure::new("disc-focus", "Advanced options").detail("3").force_state(Some(Interaction::FocusVisible)).into_any_element()], cx))
            .child(row("Disabled", [Disclosure::new("disc-dis", "Advanced options").detail("3").disabled(true).into_any_element()], cx)), cx))
        .child(section("Heading", None, specimen(cx).child(div().w(px(480.)).flex().flex_col().gap(px(4.))
            .child(Disclosure::new("disclosure-heading", "Linked mentions").heading().detail("12").open(true))
            .child(div().pl(px(24.)).flex().flex_col().gap(px(2.)).children([("Weekly review", "…the reading list from Monday…"), ("Reading list", "…carried over to the next review…")].map(|(title, quote)| div().flex().flex_col().py(px(4.)).child(div().text_style(Type::Body).child(title)).child(div().text_style(Type::Small).text_color(c.muted_foreground).child(quote)))))
            .child(Disclosure::new("disclosure-heading-2", "Unlinked mentions").heading().detail("4").mt(px(4.)))), cx))
        .child(section("Usage", None, code("Disclosure::new(\"more\", \"More options\").open(self.more)\n    .on_toggle(cx.listener(|this, open: &bool, _, cx| this.more = *open))", cx), cx))
}

pub fn pager(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let at = gallery.demo.pager;
    let live = Pager::new("pager-live")
        .previous("Newer")
        .next("Older")
        .page(at + 1, 7)
        .label(format!("{}–{} of 342", at * 50 + 1, ((at + 1) * 50).min(342)))
        .when(at > 0, |p| {
            p.on_previous(cx.listener(|this, _, _, cx| {
                this.demo.pager -= 1;
                this.act("Newer", cx);
            }))
        })
        .when(at < 6, |p| {
            p.on_next(cx.listener(|this, _, _, cx| {
                this.demo.pager += 1;
                this.act("Older", cx);
            }))
        });
    page(cx)
        .child(page_header("Pager", "Previous and next pages of a long list, and where the reader is between them.", "ui::Pager", cx))
        .child(section("Example", None, specimen(cx).child(probe("pager-live", live)).child(readout(gallery, cx)), cx))
        .child(section("Ends", Some("On the first page the newer button is disabled; on the last, the older one."), specimen(cx)
            .child(row("First page", [Pager::new("pager-first").previous("Newer").next("Older").page(0, 7).label("1–50 of 342").on_next(|_, _, _| {}).into_any_element()], cx))
            .child(row("Last page", [Pager::new("pager-last").previous("Newer").next("Older").page(6, 7).label("301–342 of 342").on_previous(|_, _, _| {}).into_any_element()], cx))
            .child(row("Page count", [Pager::new("pager-count").page(1, 7).on_previous(|_, _, _| {}).on_next(|_, _, _| {}).into_any_element()], cx)), cx))
        .child(section("States", Some("The next button hovered, pressed and focused from the keyboard."), specimen(cx)
            .child(row("Hover", [Pager::new("pager-hover").page(1, 7).on_previous(|_, _, _| {}).on_next(|_, _, _| {}).force_state(Some(Interaction::Hover)).into_any_element()], cx))
            .child(row("Pressed", [Pager::new("pager-pressed").page(1, 7).on_previous(|_, _, _| {}).on_next(|_, _, _| {}).force_state(Some(Interaction::Pressed)).into_any_element()], cx))
            .child(row("Focus", [Pager::new("pager-focus").page(1, 7).on_previous(|_, _, _| {}).on_next(|_, _, _| {}).force_state(Some(Interaction::FocusVisible)).into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Pager::new(\"bookmarks\").previous(\"Newer\").next(\"Older\").page(2, 7)\n    .label(\"51–100 of 342\").on_previous(..).on_next(..)", cx), cx))
}

pub fn callout(cx: &App) -> Div {
    let examples = specimen(cx)
        .w(px(520.))
        .child(Callout::new("Notes that link here will appear here."))
        .child(
            Callout::new("This note is in another vault.")
                .tone(Tone::Neutral)
                .action(Button::new("callout-open").label("Open vault").outline().small()),
        )
        .child(
            Callout::new("Your Mac didn't show the last notification.")
                .title("Notifications are off")
                .tone(Tone::Warning)
                .action(Button::new("callout-settings").label("Open System Settings").outline().small()),
        )
        .child(Callout::new("The folder couldn't be created: a file has that name.").tone(Tone::Danger))
        .child(Callout::new("Imported 214 bookmarks.").tone(Tone::Success).icon("check"));
    page(cx)
        .child(page_header("Callout", "An inline notice in the flow of a pane or dialog. A Toast floats over content instead; a Field's error belongs to one control.", "ui::Callout", cx))
        .child(section("Tones", None, examples, cx))
        .child(section("Usage", None, code("Callout::new(\"Your Mac didn't show the last notification.\").tone(Tone::Warning)\n    .action(Button::new(\"settings\").label(\"Open System Settings\").small())", cx), cx))
}

/// A stand-in for the surface banners attach to (a chat composer).
fn composer_stand_in(c: &Colors) -> Div {
    div()
        .h(px(64.))
        .rounded(px(16.))
        .border_1()
        .border_color(c.input)
        .bg(c.surface_sunken)
        .px(px(14.))
        .pt(px(12.))
        .text_color(c.muted_foreground)
        .child("Ask about your notes")
}

pub fn banner(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let queue_row = |id: &'static str, text: &'static str| {
        banner_row(id)
            .child(banner_icon(Some(Icon::new("grip-vertical").size_px(px(14.)).color(c.muted_foreground).into_any_element())))
            .child(banner_content().text_color(c.foreground).child(text))
            .child(
                banner_actions()
                    .child(Button::new(SharedString::from(format!("{id}-edit"))).icon("pencil").ghost().xsmall())
                    .child(Button::new(SharedString::from(format!("{id}-steer"))).icon("corner-up-right").label("Steer").ghost().xsmall())
                    .child(Button::new(SharedString::from(format!("{id}-x"))).icon("x").ghost().xsmall()),
            )
    };
    let stacked = div()
        .w(px(560.))
        .flex()
        .flex_col()
        .child(
            Banner::new("gallery-queue")
                .icon(Icon::new("list-ordered").size_px(px(14.)).color(c.muted_foreground))
                .content(div().text_color(c.muted_foreground).child("Queued"))
                .action(div().text_color(c.muted_foreground).child("2"))
                .collapsible(true, |_, _, _| {})
                .row(queue_row("gallery-queued-1", "Make it short"))
                .row(queue_row("gallery-queued-2", "Then list the sources")),
        )
        .child(
            Banner::new("gallery-approval")
                .stacked(true)
                .tone(Tone::Warning)
                .spacious()
                .icon(Icon::new("shield").size_px(px(14.)).color(c.warning))
                .content(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(div().text_style(Type::Caption).text_color(c.warning).child("Command approval"))
                        .child(div().font_family(crate::tokens::MONO).child("ls Ideas")),
                )
                .action(Button::new("gallery-deny").label("Deny").outline().xsmall())
                .action(Button::new("gallery-allow").label("Allow once").primary().xsmall()),
        )
        .child(composer_stand_in(&c));
    let error = div()
        .w(px(560.))
        .flex()
        .flex_col()
        .child(
            Banner::new("gallery-error")
                .tone(Tone::Danger)
                .icon(Icon::new("circle-alert").size_px(px(14.)).color(c.danger))
                .content("Codex stopped: the connection closed.")
                .on_dismiss("Dismiss", |_, _, _| {}),
        )
        .child(composer_stand_in(&c));
    page(cx)
        .child(page_header("Banner", "A strip attached to the top of the surface below it: a composer's approvals, questions, queue and notices (T3 Code's ComposerBanner). Its foot tucks under the surface; one that follows another squares off beneath it.", "ui::Banner", cx))
        .child(section("A queue over an approval", Some("Rows in a banner use banner_row with banner_icon, banner_content and banner_actions, so they line up with the header."), stacked, cx))
        .child(section("Danger, dismissible", None, error, cx))
        .child(section("States", Some("The row's actions are ghost buttons: hover fills them; keyboard focus rings them."), specimen(cx).w(px(560.))
            .child(row("Hover", [Button::new("banner-st-hover").icon("pencil").ghost().xsmall().force_state(Some(Interaction::Hover)).into_any_element(), Button::new("banner-st-steer").icon("corner-up-right").label("Steer").ghost().xsmall().force_state(Some(Interaction::Hover)).into_any_element()], cx))
            .child(row("Focus", [Button::new("banner-st-focus").label("Allow once").primary().xsmall().force_state(Some(Interaction::FocusVisible)).into_any_element(), Button::new("banner-st-deny").label("Deny").outline().xsmall().force_state(Some(Interaction::FocusVisible)).into_any_element()], cx))
            .child(row("Disabled", [Button::new("banner-st-dis").label("Allow once").primary().xsmall().disabled(true).into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Banner::new(\"approval\").tone(Tone::Warning).spacious()\n    .icon(Icon::new(\"shield\"))\n    .content(details)\n    .action(Button::new(\"allow\").label(\"Allow once\").primary().xsmall())\n// then the composer, drawn after it", cx), cx))
}

pub fn choice_row(cx: &App) -> Div {
    let list = specimen(cx)
        .w(px(420.))
        .gap(px(2.))
        .child(ChoiceRow::new("gallery-choice-1", "Formal").description("For sharing").shortcut(1).selected(true))
        .child(ChoiceRow::new("gallery-choice-2", "Casual").description("For yourself").shortcut(2))
        .child(ChoiceRow::new("gallery-choice-3", "Bullet points").shortcut(3))
        .child(ChoiceRow::new("gallery-choice-4", "Unavailable").description("Disabled while answering").shortcut(4).disabled(true));
    let one = |id: &'static str, selected: bool, state: Option<Interaction>, disabled: bool| {
        div()
            .w(px(300.))
            .child(
                ChoiceRow::new(id, "Casual")
                    .description("For yourself")
                    .shortcut(2)
                    .selected(selected)
                    .force_state(state)
                    .disabled(disabled),
            )
            .into_any_element()
    };
    let states = specimen(cx)
        .child(row("Rest", [one("cr-rest", false, None, false)], cx))
        .child(row("Hover", [one("cr-hover", false, Some(Interaction::Hover), false)], cx))
        .child(row("Pressed", [one("cr-pressed", false, Some(Interaction::Pressed), false)], cx))
        .child(row("Focus", [one("cr-focus", false, Some(Interaction::FocusVisible), false)], cx))
        .child(row("Chosen", [one("cr-chosen", true, None, false)], cx))
        .child(row("Chosen, focus", [one("cr-chosen-f", true, Some(Interaction::FocusVisible), false)], cx))
        .child(row("Disabled", [one("cr-dis", false, None, true)], cx));
    page(cx)
        .child(page_header("Choice row", "One answer in a list of choices: a chat question's options. Chosen rows show a check; the rest their number key. Tab focuses a row; Space or Return chooses it.", "ui::ChoiceRow", cx))
        .child(section("Example", None, list, cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("ChoiceRow::new(\"tone-0\", \"Formal\").description(\"For sharing\").shortcut(1).selected(true)", cx), cx))
}

pub fn toast(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let stage = |el: Div| {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .p(px(24.))
            .rounded(crate::tokens::radius::LG)
            .bg(c.background)
            .child(el.w(px(380.)))
    };
    let kinds = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(Toast::new("Page saved to Saved pages").tone(Tone::Success).on_dismiss("toast-x-1", |_, _, _| {}))
        .child(
            Toast::new("3 notes link here")
                .tone(Tone::Accent)
                .description("Open Linked mentions to see them.")
                .on_dismiss("toast-x-7", |_, _, _| {}),
        )
        .child(Toast::new("Calendar is read-only").tone(Tone::Warning).on_dismiss("toast-x-2", |_, _, _| {}))
        .child(
            Toast::new("Couldn't reach the server")
                .tone(Tone::Danger)
                .description("Changes are kept here and sent when you're back online.")
                .action(Button::new("toast-retry").label("Retry").outline().small())
                .on_dismiss("toast-x-3", |_, _, _| {}),
        );
    let plain = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            Toast::new("Moved “Plan.md” to Trash")
                .icon("trash")
                .action(Button::new("toast-undo").label("Undo").outline().small())
                .on_dismiss("toast-x-5", |_, _, _| {}),
        )
        .child(Toast::new("Copied link").icon("link").on_dismiss("toast-x-6", |_, _, _| {}))
        .child(
            Toast::new("Export finished")
                .tone(Tone::Success)
                .description("Weekly review.pdf · 2.4 MB in Downloads")
                .action(Button::new("toast-show").label("Show").outline().small())
                .on_dismiss("toast-x-4", |_, _, _| {}),
        );
    // Each control on a toast in its states: the action is a small outline
    // button, the × a quiet one.
    let undo = |id: &'static str, state: Option<Interaction>| {
        Toast::new("Moved “Plan.md” to Trash").icon("trash").action(Button::new(id).label("Undo").outline().small().force_state(state))
    };
    let states = [
        ("Rest", undo("toast-st-0", None).on_dismiss("toast-st-x0", |_, _, _| {})),
        ("Action hover", undo("toast-st-1", Some(Interaction::Hover)).on_dismiss("toast-st-x1", |_, _, _| {})),
        ("Action pressed", undo("toast-st-2", Some(Interaction::Pressed)).on_dismiss("toast-st-x2", |_, _, _| {})),
        ("Action focus", undo("toast-st-3", Some(Interaction::FocusVisible)).on_dismiss("toast-st-x3", |_, _, _| {})),
        ("× hover", undo("toast-st-4", None).on_dismiss("toast-st-x4", |_, _, _| {}).dismiss_state(Some(Interaction::Hover))),
        ("× focus", undo("toast-st-5", None).on_dismiss("toast-st-x5", |_, _, _| {}).dismiss_state(Some(Interaction::FocusVisible))),
    ]
    .map(|(label, toast)| row(label, [toast.w(px(380.)).into_any_element()], cx));
    // Several at once: newest at the bottom, 8 px apart, in the pane's
    // bottom-right corner, over its content.
    let content = (0..6).map(|i| {
        div().h(px(10.)).w(px(if i % 3 == 2 { 220. } else { 340. })).rounded(crate::tokens::radius::SM).bg(c.foreground.opacity(0.06))
    });
    let stack = div()
        .relative()
        .w(px(640.))
        .h(px(300.))
        .rounded(crate::tokens::radius::LG)
        .border_1()
        .border_color(c.border)
        .bg(c.surface)
        .overflow_hidden()
        .child(div().p(px(24.)).flex().flex_col().gap(px(14.)).children(content))
        .child(
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                .w(px(360.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(Toast::new("Copied link").icon("link").on_dismiss("toast-sk-1", |_, _, _| {}))
                .child(Toast::new("Page saved to Saved pages").tone(Tone::Success).on_dismiss("toast-sk-2", |_, _, _| {}))
                .child(
                    Toast::new("Couldn't reach the server")
                        .tone(Tone::Danger)
                        .description("Changes are kept here and sent when you're back online.")
                        .action(Button::new("toast-sk-retry").label("Retry").outline().small())
                        .on_dismiss("toast-sk-3", |_, _, _| {}),
                ),
        );
    page(cx)
        .child(page_header("Toast", "A short notice about something that just happened, floating over the content with an optional action. The caller places it and decides how long it stays.", "ui::Toast", cx))
        .child(section("Kinds", Some("Success, info, warning and error: the icon carries the kind, the frame stays the same. A description turns the message into a title."), specimen(cx).child(stage(kinds)), cx))
        .child(section("With actions", Some("Actions are small outline buttons on the first line; × dismisses."), specimen(cx).child(stage(plain)), cx))
        .child(section("States", Some("The action is a small outline button and the × a quiet icon button, with their own hover, press and keyboard focus."), specimen(cx).children(states), cx))
        .child(section("Stacked", Some("Several at once stack in the pane's corner, newest at the bottom, 8 px apart, over the content."), specimen(cx).child(stack), cx))
        .child(section("Usage", None, code("Toast::new(\"Moved to Trash\").icon(\"trash\")\n    .action(Button::new(\"undo\").label(\"Undo\").outline().xsmall().on_click(..))\nToast::new(\"Couldn't reach the server\").tone(Tone::Danger)\n    .description(\"Changes are kept here.\").on_dismiss(\"dismiss\", |_, _, cx| ..)", cx), cx))
}

pub fn icon_tile(cx: &App) -> Div {
    let tones = specimen(cx).child(
        div()
            .flex()
            .gap(px(12.))
            .children(Tone::ALL.into_iter().map(|tone| IconTile::new("bell").tone(tone).box_size(px(32.)).into_any_element())),
    );
    // Each shape at each size on the 4 px grid, the glyph scaling with the tile.
    let sizes = [24., 32., 40.];
    let shape_row = |label: &str, make: &dyn Fn(f32) -> IconTile| {
        row(label, sizes.map(|side| div().w(px(56.)).flex().justify_center().child(make(side).box_size(px(side))).into_any_element()), cx)
    };
    let shapes = specimen(cx)
        .child(shape_row("Square", &|_| IconTile::new("calendar-days").tone(Tone::Success)))
        .child(shape_row("Round", &|_| IconTile::new("message-square").tone(Tone::Accent).round()))
        .child(shape_row("Solid", &|_| IconTile::new("star").tone(Tone::Warning).solid()));
    // The palette's kinds take the theme's colours, edged.
    let c = *crate::colors(cx);
    let kinds = [
        ("Pages", "file-text", c.accent),
        ("Blocks", "text-align-start", c.muted_foreground),
        ("Drawings", "pen-line", c.warning),
        ("Web", "globe", c.info),
        ("Applets", "layout-grid", c.success),
    ];
    let hues = specimen(cx).child(div().flex().gap(px(4.)).children(kinds.iter().map(|(name, icon, color)| {
        div()
            .w(px(64.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(IconTile::new(icon).color(*color).edged().box_size(px(32.)))
            .child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(*name))
            .into_any_element()
    })));
    page(cx)
        .child(page_header("Icon tile", "An icon on a tinted tile or circle: a notification's kind, an applet in the launcher, an empty state's picture.", "ui::IconTile", cx))
        .child(section("Tones", None, tones, cx))
        .child(section("Shapes and sizes", None, shapes, cx))
        .child(section("Kind colours", Some("The ⌘K palette's kinds of rows in the theme's own colours (accent, muted, warning, info, success), with a hairline edge (edged)."), hues, cx))
        .child(section("In rows", Some("A kind tile in a list row at rest, hovered and selected."), specimen(cx).child(div().w(px(320.)).flex().flex_col().gap(px(2.))
            .child(ListItem::new("it-row-rest", "Weekly review").prefix(IconTile::new("file-text").color(c.accent).edged().box_size(px(20.))).detail("Page"))
            .child(ListItem::new("it-row-hover", "Sketches").prefix(IconTile::new("pen-line").color(c.warning).edged().box_size(px(20.))).detail("Drawing").force_state(Some(Interaction::Hover)))
            .child(ListItem::new("it-row-sel", "Tailwind CSS").prefix(IconTile::new("globe").color(c.info).edged().box_size(px(20.))).detail("Web").selected(true))), cx))
        .child(section("Usage", None, code("IconTile::new(\"bell\").tone(Tone::Accent).round().box_size(px(24.))\nIconTile::new(\"file-text\").color(c.accent).edged().box_size(px(32.))", cx), cx))
}

pub fn filter_tabs(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let labels = [("All", "12"), ("Pages", "2"), ("Blocks", "3"), ("Drawings", "2"), ("Web", "1"), ("Applets", "3")];
    let live = FilterTabs::new("filter-live")
        .tabs(labels.iter().map(|(label, n)| FilterTab::new(*label).count(*n)))
        .selected(gallery.demo.filter_tab)
        .on_change(cx.listener(move |this, index: &usize, _, cx| {
            this.demo.filter_tab = *index;
            this.act(labels[*index].0, cx);
        }));
    let scopes = FilterTabs::new("filter-scopes")
        .tab(FilterTab::new("This workspace").count("8"))
        .tab(FilterTab::new("All workspaces").count("23"))
        .selected(1);
    // A panel's tabs: the full width, shared equally (Learn's Progress panel).
    let filled = div().w(px(420.)).child(
        FilterTabs::new("filter-fill")
            .tab(FilterTab::new("Progress").count("3"))
            .tab(FilterTab::new("Next").count("5"))
            .tab(FilterTab::new("Upcoming").count("5"))
            .tab(FilterTab::new("Overdue").count("1"))
            .fill(),
    );
    let states = specimen(cx)
        .child(row(
            "Hover",
            [FilterTabs::new("filter-hover").tabs(["One", "Two", "Three"]).force_state(Some((2, Interaction::Hover))).into_any_element()],
            cx,
        ))
        .child(row(
            "Focus",
            [FilterTabs::new("filter-focus")
                .tabs(["One", "Two", "Three"])
                .force_state(Some((0, Interaction::FocusVisible)))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Disabled",
            [FilterTabs::new("filter-disabled").tab("One").tab(FilterTab::new("Two").disabled(true)).tab("Three").into_any_element()],
            cx,
        ))
        .child(row("No counts", [FilterTabs::new("filter-plain").tabs(["All", "Pages", "Blocks"]).selected(1).into_any_element()], cx));
    page(cx)
        .child(page_header("Filter tabs", "Filters with counts in a sunken track; the chosen one's raised indicator slides to it (240 ms, ease-out; it jumps under reduced motion). The ⌘K palette's kinds and its tab scopes. ← and → move and choose.", "ui::FilterTabs", cx))
        .child(section("Example", None, specimen(cx).child(row("Kinds", [probe("filter-live", live).into_any_element()], cx)).child(row("Scopes", [scopes.into_any_element()], cx)).child(row("Fill", [filled.into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("FilterTabs::new(\"kinds\")\n    .tab(FilterTab::new(\"All\").count(\"12\"))\n    .tab(FilterTab::new(\"Pages\").count(\"2\"))\n    .selected(self.kind)\n    .on_change(cx.listener(|this, index: &usize, _, cx| this.set_kind(*index, cx)))", cx), cx))
}

pub fn popover(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let active = gallery.demo.list.min(3);
    let rows = [("Open task", "file-text", None), ("Start focus", "timer", Some("F")), ("Show in note", "notebook-text", None)];
    let panel = Panel::popover()
        .w(px(260.))
        .child(menu_label("Task", cx))
        .children(rows.into_iter().enumerate().map(|(index, (label, icon, key))| {
            MenuRow::new(("pop-row", index), label)
                .icon(icon)
                .active(active == index)
                .when_some(key, |row, key| row.hint(Kbd::new(key)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.demo.list = index;
                    this.act(label, cx);
                }))
        }))
        .child(MenuRow::new("pop-snooze", "Snooze").icon("alarm-clock").disabled(true))
        .child(menu_separator(cx))
        .child(
            MenuRow::new("pop-priority", "Priority 1")
                .prefix(Icon::new("flag").size(crate::IconSize::Sm).color(crate::colors(cx).danger))
                .checked(true),
        )
        .child(MenuRow::new("pop-delete", "Delete task").icon("trash").danger());
    let c = *crate::colors(cx);
    // The popover under the trigger that opened it (shown open: selected,
    // no tooltip), 4 px below it, on the window's colour.
    let anchored = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .p(px(24.))
        .rounded(crate::tokens::radius::LG)
        .bg(c.background)
        .child(Button::new("pop-trigger").label("Task").icon("square-check").trailing_icon("chevron-down").outline().open(true))
        .child(panel);
    page(cx)
        .child(page_header("Popover & menu rows", "A floating panel (`Panel::popover`) with menu-like rows: an icon or any prefix, detail, a hint, the keyboard's row, a check, danger. `popover_at` places it and closes it on a press outside, recording the press under its key so the trigger it landed on leaves it closed (`ui::press`); `on_press` rows keep a text field's focus (suggestions).", "ui::Panel · ui::MenuRow · ui::popover_at", cx))
        .child(section("Example", Some("Open under its trigger: a group label, the keyboard's row, a key hint, a disabled row, a check and a destructive row."), specimen(cx).child(probe("popover", anchored)).child(readout(gallery, cx)), cx))
        .child(section("Usage", None, code("popover_at(\"task-menu\", at, Panel::popover().w(px(260.))\n    .child(MenuRow::new(\"open\", \"Open task\").icon(\"file-text\").on_click(..))\n    .child(menu_separator(cx))\n    .child(MenuRow::new(\"delete\", \"Delete task\").icon(\"trash\").danger()), |window, cx| close(..))\n// The trigger: if ui::press::reopens_click(\"task-menu\", event) { return; }", cx), cx))
}

pub fn scope(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let base = *crate::colors(cx);
    let sepia = Colors {
        background: hsla(36. / 360., 0.45, 0.88, 1.),
        surface: hsla(36. / 360., 0.45, 0.92, 1.),
        surface_sunken: hsla(36. / 360., 0.35, 0.84, 1.),
        foreground: hsla(30. / 360., 0.3, 0.22, 1.),
        // Muted text and the accent dark enough for 4.5:1 on the page.
        muted_foreground: hsla(30. / 360., 0.2, 0.34, 1.),
        border: hsla(30. / 360., 0.3, 0.22, 0.14),
        input: hsla(30. / 360., 0.3, 0.22, 0.2),
        hover: hsla(30. / 360., 0.3, 0.22, 0.07),
        hover_foreground: hsla(30. / 360., 0.3, 0.18, 1.),
        selected: hsla(25. / 360., 0.55, 0.45, 0.15),
        selected_foreground: hsla(25. / 360., 0.55, 0.35, 1.),
        accent: hsla(25. / 360., 0.55, 0.36, 1.),
        primary: hsla(25. / 360., 0.55, 0.36, 1.),
        primary_hover: hsla(25. / 360., 0.55, 0.31, 1.),
        primary_foreground: hsla(36. / 360., 0.45, 0.96, 1.),
        ring: hsla(25. / 360., 0.55, 0.36, 1.),
        ..base
    };
    let sample = |id: &'static str, cx: &mut Context<Gallery>| {
        let c = crate::colors(cx);
        let _ = c;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .w(px(300.))
            .rounded(crate::tokens::radius::LG)
            .border_1()
            .child(div().text_style(Type::BodyStrong).child("Reader settings"))
            .child(
                Segmented::new(SharedString::from(format!("{id}-seg")))
                    .segments(["Narrow", "Medium", "Wide"])
                    .selected(1)
                    .full_width()
                    .with_size(Size::Sm),
            )
            .child(Switch::new(SharedString::from(format!("{id}-sw"))).label("Justify text").checked(gallery.demo.switches[0]).trailing())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(Button::new(SharedString::from(format!("{id}-primary"))).label("Done").primary().small())
                    .child(Button::new(SharedString::from(format!("{id}-ghost"))).label("Reset").ghost().small()),
            )
            // States take the scope too: focus ring, hover, disabled.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(Button::new(SharedString::from(format!("{id}-rest"))).label("Rest").outline().small())
                    .child(
                        Button::new(SharedString::from(format!("{id}-focus")))
                            .label("Focus")
                            .outline()
                            .small()
                            .force_state(Some(Interaction::FocusVisible)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{id}-hover")))
                            .label("Hover")
                            .outline()
                            .small()
                            .force_state(Some(Interaction::Hover)),
                    )
                    .child(Button::new(SharedString::from(format!("{id}-off"))).label("Disabled").outline().small().disabled(true)),
            )
    };
    let app = sample("scope-app", cx).border_color(base.border).bg(base.surface);
    let scoped = crate::themed(sepia, sample("scope-sepia", cx).border_color(sepia.border).bg(sepia.surface).text_color(sepia.foreground));
    let media = base.media();
    let stage =
        crate::themed(media, sample("scope-media", cx).border_color(media.border).bg(media.background).text_color(media.foreground));
    let labelled = |what: &'static str, el: AnyElement| div().flex().flex_col().gap(px(8.)).child(caption(what, cx)).child(el);
    page(cx)
        .child(page_header("Theme scope", "A subtree drawn with its own colours, as CSS variables set on an element: an epub reader's Sepia or Night page, the dark media viewer. Every component inside reads the scope's colours; popovers it defers draw in the window's theme.", "ui::themed · Colors::media", cx))
        .child(section("The same controls, three scopes", Some("The window's theme, a reader's Sepia page and the media viewer's dark stage: one set of controls, each scope's colours."), specimen(cx).child(div().flex().flex_wrap().gap(px(16.)).child(labelled("Window theme", app.into_any_element())).child(labelled("Sepia page", probe("scoped", scoped).into_any_element())).child(labelled("Media stage (Colors::media)", stage.into_any_element()))), cx))
        .child(section("Usage", None, code("// The reader's controls take its page's colours.\nui::themed(self.colors.ui(*ui::colors(cx)), root)\n// A lightbox: graphite neutrals with the theme's accent.\nui::themed(ui::colors(cx).media(), viewer)", cx), cx))
}

pub fn composer(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let c = *crate::colors(cx);
    let bar = |size: Size, prefix: &'static str, cx: &mut Context<Gallery>| {
        let id = |name: &str| SharedString::from(format!("{prefix}-{name}"));
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                ComposerControl::new(id("at"))
                    .with_size(size)
                    .icon("at-sign")
                    .tooltip("Attach a note")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Attach a note", cx))),
            )
            .child(ComposerControl::new(id("clip")).with_size(size).icon("paperclip").tooltip("Attach files"))
            .child(
                ComposerControl::new(id("model"))
                    .with_size(size)
                    .icon("sparkles")
                    .label("GPT-5.5")
                    .chevron()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Model", cx))),
            )
            .child(ComposerControl::new(id("effort")).with_size(size).label("High").chevron())
            .child(ComposerControl::new(id("mode")).with_size(size).icon("shield-off").label("Full access"))
    };
    // The composer's raised surface, as the chat draws it.
    let surface = |content: Div| {
        div()
            .w(px(560.))
            .p(px(8.))
            .rounded(px(16.))
            .bg(c.surface)
            .border_1()
            .border_color(c.foreground.opacity(0.06))
            .shadow(vec![crate::Elevation::rim_flush(c.foreground, 0.03)])
            .child(content)
    };
    let state = |name: &str, control: ComposerControl| {
        div().flex().flex_col().items_center().gap(px(8.)).w(px(96.)).child(control).child(caption(name.to_owned(), cx)).into_any_element()
    };
    let states = div().flex().gap(px(8.)).children([
        state("Rest", ComposerControl::new("cc-rest").label("High").chevron()),
        state("Open", ComposerControl::new("cc-open").label("High").chevron().open(true)),
        state("Disabled", ComposerControl::new("cc-dis").label("High").chevron().disabled(true)),
        state("Icon only", ComposerControl::new("cc-icon").icon("paperclip")),
        state("Small", ComposerControl::new("cc-small").label("High").chevron().small()),
    ]);
    let live = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Spinner::new("cc-spin").size(IconSize::Sm))
                .child(div().text_style(Type::Large).text_color(c.muted_foreground).child("Running")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Icon::new("brain").size(IconSize::Md))
                .child(div().text_style(Type::Large).child(Shimmer::new("cc-thinking", "Thinking"))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Icon::new("terminal").size(IconSize::Md))
                .child(div().text_style(Type::Large).child(Shimmer::new("cc-tool", "Ran rg -n \"garden\" Notes/"))),
        );
    page(cx)
        .child(page_header("Composer controls", "The toolbar beside a chat's Send button: model, effort, permissions and attach triggers (T3 Code's ComposerControl). 28 px, 14 px medium at 80 % ink, muted 16 px icons; 24 px and 12 px in narrow panes. A press keeps the composer focused. Spinner and Shimmer mark live work.", "ui::ComposerControl", cx))
        .child(section("Toolbar", None, specimen(cx).child(probe("composer-bar", surface(bar(Size::Md, "cc-md", cx)))).child(surface(bar(Size::Sm, "cc-sm", cx))).child(readout(gallery, cx)), cx))
        .child(section("States", None, specimen(cx).child(states), cx))
        .child(section("Live work", Some("ui::Spinner for a step that runs; ui::Shimmer sweeps a light across a live label every 2.2 s, in 30 steps (plain text with reduced motion)."), specimen(cx).child(live), cx))
        .child(section("Usage", None, code("ComposerControl::new(\"chat-model\")\n    .leading(provider_icon)\n    .label(model)\n    .chevron()\n    .open(picker_open)\n    .on_click(cx.listener(|this, _, window, cx| ..))\n\nShimmer::new(\"step-label\", \"Thinking\").color(c.muted_foreground)", cx), cx))
}

pub fn chat_parts(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let c = *crate::colors(cx);
    let inline = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .text_style(Type::Small)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(c.warning)
                .child(Icon::new("shield").size(IconSize::Xs).color(c.warning))
                .child("Waiting for approval"),
        )
        .child(
            InlineButton::new("cp-allow")
                .label("Allow once")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Allow once", cx))),
        )
        .child(InlineButton::new("cp-session").label("Allow for this chat"))
        .child(
            InlineButton::new("cp-deny").label("Deny").muted().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Deny", cx))),
        );
    let diff = "@@ -3,4 +3,5 @@\n # Garden\n-Water weekly.\n+Water the roots weekly,\n+not the leaves.\n Shade for ferns.\n Sun for cacti.";
    let bars = div().flex().items_end().gap(px(16.)).children((1..=4).map(|n| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(EffortBars::new(n, 4))
            .child(caption(["Low", "Medium", "High", "Extra high"][n - 1], cx))
            .into_any_element()
    }));
    let live = div().flex().items_center().gap(px(16.)).child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(Pulse::new("cp-pulse", Icon::new("circle-dot-dashed").size(IconSize::Md).color(c.info)))
            .child(div().text_color(c.info).child("Working 1m 20s")),
    );
    page(cx)
        .child(page_header("Chat parts", "Pieces of a chat's timeline after T3 Code: inline text buttons for an approval on its step, a diff with tinted lines and numbers, effort bars, a file card, a pulsing live status. MediaGrid shows a message's pictures above its bubble (one 192 px tall, or a 320 px collage).", "ui::InlineButton · DiffView · EffortBars · FileCard · Pulse · MediaGrid", cx))
        .child(section("Inline buttons", Some("Text buttons in a line: the default tone for the main answer, muted for the quieter one; underlined under the pointer."), specimen(cx).child(probe("chat-parts-inline", inline)).child(readout(gallery, cx)), cx))
        .child(section("Diff", Some("Additions and removals on 10 % tints of success and danger, old and new line numbers, a sign column; mono 12 / 18."), specimen(cx).child(div().w(px(520.)).child(DiffView::new("cp-diff", diff))), cx))
        .child(section("Effort", None, specimen(cx).child(bars), cx))
        .child(section("File card", None, specimen(cx).child(FileCard::new("cp-file", "Garden survey.pdf").detail("2.4 MB · PDF").icon("file-text")), cx))
        .child(section("Live status", Some("Pulse steps its child between full and half opacity over 2 s."), specimen(cx).child(live), cx))
        .child(section("Usage", None, code("InlineButton::new(\"approve\").label(\"Approve\").on_click(..)\nDiffView::new(\"diff\", &diff).max_height(px(256.))\nEffortBars::new(3, 4)\nFileCard::new(\"file\", name).detail(size).icon(\"file-text\")\nPulse::new(\"working\", Icon::new(\"circle-dot-dashed\"))\nMediaGrid::new(\"images\", paths).on_open(|index, window, cx| ..)", cx), cx))
}
