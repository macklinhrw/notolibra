//! Foundations: the tokens themselves.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::story::{self, caption, code, page, page_header, section, specimen};
use crate::components::*;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, IconSize, Size, Type, radius};

pub fn colour(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let roles: std::collections::HashMap<&'static str, (Hsla, &'static str)> =
        c.roles().into_iter().map(|(name, color, what)| (name, (color, what))).collect();
    // A fill role is a block; a text role is "Aa" on the fill it's read on,
    // with its contrast ratio there; a state is shown beside the rest it
    // changes (rest | state); an edge is a line and the ring a ring.
    #[derive(Clone, Copy)]
    enum Show {
        Fill,
        Text(Hsla),
        State(Hsla),
        Edge,
        Ring,
    }
    let swatch = |name: &'static str, show: Show| {
        let (color, what) = roles.get(name).copied().unwrap_or((c.foreground, ""));
        let face = match show {
            Show::Text(fill) => div()
                .size_full()
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child("Aa"),
            Show::Fill => div().size_full().bg(color),
            Show::State(base) => div()
                .size_full()
                .flex()
                .bg(base)
                .text_style(Type::Caption)
                .text_color(c.muted_foreground)
                .child(div().flex_1().flex().items_center().justify_center().child("rest"))
                .child(div().flex_1().flex().items_center().justify_center().bg(color).text_color(c.foreground).child(
                    if name.contains("hover") {
                        "hover"
                    } else if name.starts_with("pressed") {
                        "pressed"
                    } else if name.starts_with("select") || name == "tab_active" {
                        "selected"
                    } else {
                        "tint"
                    },
                )),
            Show::Edge => div()
                .size_full()
                .bg(c.surface)
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(96.)).h(px(24.)).rounded(radius::MD).border_1().border_color(color)),
            Show::Ring => div()
                .size_full()
                .bg(c.surface)
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(96.)).h(px(24.)).rounded(radius::MD).border_2().border_color(color)),
        };
        let on = match show {
            Show::Text(fill) => Some(fill),
            Show::Edge | Show::Ring => Some(c.surface),
            _ => None,
        };
        let ratio = on.map(|fill| format!("{:.1}:1", crate::tint::contrast(color, fill)));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w(px(164.))
            .child(div().h(px(48.)).mb(px(4.)).rounded_clip(radius::LG).border_1().border_color(c.border).bg(c.background).child(face))
            .child(story::mono(name, cx))
            .child(caption(what, cx))
            .child(caption(
                match ratio {
                    Some(r) => format!("{} · {r}", hex(color)),
                    // A theme can give two surface roles one colour: say so.
                    None if name != "background" && matches!(show, Show::Fill) && color == c.background => {
                        format!("{} · = background", hex(color))
                    }
                    None => hex(color),
                },
                cx,
            ))
    };
    let group = |title: &'static str, items: Vec<(&'static str, Show)>| {
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().text_style(Type::Large).font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child(title))
            .child(
                div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(20.)).children(items.into_iter().map(|(name, show)| swatch(name, show))),
            )
    };
    let surface = Show::Text(c.surface);
    let over = Show::State(c.surface);
    let groups = vec![
        group(
            "Surfaces",
            vec![
                ("background", Show::Fill),
                ("surface", Show::Fill),
                ("surface_sunken", Show::Fill),
                ("document", Show::Fill),
                ("document_code", Show::Fill),
            ],
        ),
        group(
            "Text",
            vec![
                ("foreground", surface),
                ("muted_foreground", surface),
                ("link", surface),
                ("link_hover", surface),
                ("document_foreground", Show::Text(c.document)),
                ("document_muted", Show::Text(c.document)),
            ],
        ),
        group("Edges", vec![("border", Show::Edge), ("input", Show::Edge), ("ring", Show::Ring)]),
        group(
            "Hover and selection",
            vec![
                ("hover", over),
                ("hover_foreground", Show::Text(mix_over(c.hover, c.surface))),
                ("list_hover", over),
                ("quiet_hover", over),
                ("pressed()", over),
                ("selected", over),
                ("selected_foreground", Show::Text(mix_over(c.selected, c.surface))),
                ("selection", over),
            ],
        ),
        group(
            "Accent and primary",
            vec![
                ("accent", Show::Fill),
                ("accent_soft", over),
                ("accent_foreground", Show::Text(c.accent)),
                ("primary", Show::Fill),
                ("primary_hover", Show::Fill),
                ("primary_foreground", Show::Text(mix_over(c.primary, c.surface))),
            ],
        ),
        group(
            "Status",
            vec![
                ("danger", surface),
                ("success", surface),
                ("warning", surface),
                ("info", surface),
                ("danger_soft()", over),
                ("success_soft()", over),
                ("warning_surface", over),
            ],
        ),
        group(
            "Chrome",
            vec![
                ("tool_hover", over),
                ("tab_active", over),
                ("tab_active_foreground", Show::Text(c.tab_active)),
                ("tab_hover", over),
                ("drop_target", over),
                ("scrollbar", Show::Fill),
            ],
        ),
    ];
    let floating = [
        ("floating()", c.floating(), "Every menu, popover, tooltip, toast and dialog"),
        ("floating_edge()", c.floating_edge(), "Their border and separators"),
        ("floating_hover()", c.floating_hover(), "A row under the pointer"),
        ("floating_selected()", c.floating_selected(), "The chosen row"),
    ];
    let material = div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(20.)).children(floating.into_iter().map(|(name, color, what)| {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w(px(164.))
            .child(div().h(px(48.)).mb(px(4.)).rounded_clip(radius::LG).border_1().border_color(c.floating_edge()).bg(c.floating()).child(
                if name == "floating_edge()" {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(96.)).h(px(24.)).rounded(radius::MD).border_1().border_color(color))
                } else {
                    div().size_full().bg(color)
                },
            ))
            .child(story::mono(name, cx))
            .child(caption(what, cx))
            .child(caption(hex(color), cx))
    }));
    // The surfaces nested as the app draws them, and one row through its
    // states in order of emphasis.
    let nested = div()
        .w(px(420.))
        .p(px(12.))
        .rounded(radius::LG)
        .bg(c.background)
        .border_1()
        .border_color(c.border)
        .text_style(Type::Caption)
        .text_color(c.muted_foreground)
        .child("background · the window")
        .child(
            div()
                .mt(px(8.))
                .p(px(12.))
                .rounded(radius::MD)
                .bg(c.surface)
                .border_1()
                .border_color(c.border)
                .child("surface · a pane")
                .child(div().mt(px(8.)).p(px(10.)).rounded(radius::MD).bg(c.surface_sunken).child("surface_sunken · a well")),
        );
    let ladder_step = |label: &'static str, fill: Option<Hsla>, fg: Hsla, faded: bool| {
        div()
            .w(px(80.))
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(radius::MD)
            .when_some(fill, |d, f| d.bg(f))
            .text_style(Type::Body)
            .text_color(fg)
            .when(faded, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .child(label)
    };
    let ladder = div()
        .flex()
        .gap(px(4.))
        .p(px(4.))
        .rounded(radius::LG)
        .bg(c.surface)
        .border_1()
        .border_color(c.border)
        .child(ladder_step("Rest", None, c.foreground, false))
        .child(ladder_step("Hover", Some(c.hover), c.hover_foreground, false))
        .child(ladder_step("Pressed", Some(c.pressed()), c.hover_foreground, false))
        .child(ladder_step("Selected", Some(c.selected), c.selected_foreground, false))
        .child(ladder_step("Disabled", None, c.foreground, true))
        .child(ladder_step("Focus", None, c.foreground, false).border_2().border_color(c.ring))
        .child(ladder_step("Invalid", None, c.foreground, false).border_1().border_color(c.danger));
    let overview = div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(px(32.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(nested)
                .child(caption("Window, pane, well: each surface one step from the next.", cx)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ladder)
                .child(caption("A row through its states, in order of emphasis; disabled is 64% of the whole control.", cx)),
        );
    page(cx)
        .child(page_header("Colour", "Semantic roles: components read these, never a palette. The app maps the vault's theme to them in one place (app_theme.rs), so every theme gets every component right.", "ui::colors(cx)", cx))
        .child(section("At a glance", None, specimen(cx).child(overview), cx))
        .child(section("Roles", Some("Fills are drawn over the window colour, so translucent roles show as they're used. Text roles show “Aa” on the fill they're read on, with the contrast there; hover and selection fills sit beside the rest they change; edges are lines on a pane."), specimen(cx).gap(px(36.)).children(groups), cx))
        .child(section("The floating material", Some("Four colours, and only these, for every surface that floats over the panes."), specimen(cx).child(material), cx))
        .child(section("Usage", None, code("let c = ui::colors(cx);\ndiv().bg(c.surface).border_1().border_color(c.border).text_color(c.muted_foreground)", cx), cx))
}

/// A translucent `top` composited over `under`, as it shows.
fn mix_over(top: Hsla, under: Hsla) -> Hsla {
    crate::mix(under, top.opacity(1.), top.a)
}

fn hex(color: Hsla) -> String {
    let rgb = color.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    if rgb.a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
    } else {
        format!("#{:02x}{:02x}{:02x} · {:.0}%", byte(rgb.r), byte(rgb.g), byte(rgb.b), rgb.a * 100.)
    }
}

pub fn typography(cx: &App) -> Div {
    let c = crate::colors(cx);
    let weight = |w: FontWeight| {
        if w == FontWeight::NORMAL {
            "regular"
        } else if w == FontWeight::MEDIUM {
            "medium"
        } else {
            "semibold"
        }
    };
    let last = Type::ALL.len() - 1;
    // By size, then weight, so the ramp reads as one progression.
    let mut ordered = Type::ALL.to_vec();
    ordered.sort_by(|a, b| f32::from(a.size()).total_cmp(&f32::from(b.size())).then(a.weight().0.total_cmp(&b.weight().0)));
    let rows = ordered.into_iter().enumerate().map(|(i, style)| {
        div()
            .flex()
            .items_center()
            .gap(px(24.))
            .py(px(12.))
            .border_b(px(if i < last { 1. } else { 0. }))
            .border_color(c.border)
            .child(div().w(px(170.)).flex_none().flex().flex_col().gap(px(2.)).child(story::mono(&format!("Type::{style:?}"), cx)).child(
                caption(format!("{} / {} · {}", f32::from(style.size()), f32::from(style.line_height()), weight(style.weight())), cx),
            ))
            .child(div().text_style(style).text_color(c.foreground).child("Notes that link themselves together"))
    });
    let weights = [
        (FontWeight::NORMAL, "Body text, descriptions"),
        (crate::tokens::CONTROL_WEIGHT, "Control labels: buttons, segments, tabs"),
        (FontWeight::SEMIBOLD, "Titles and headings"),
    ]
    .into_iter()
    .map(|(w, what)| {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w(px(220.))
            .child(div().text_style(Type::Large).font_weight(w).text_color(c.foreground).child(format!("{} {}", weight(w), w.0 as u32)))
            .child(caption(what, cx))
    });
    // The control weight in use: body text beside a button's label.
    let in_use = div()
        .flex()
        .items_center()
        .gap(px(16.))
        .pt(px(12.))
        .border_t_1()
        .border_color(c.border)
        .child(div().text_style(Type::Body).text_color(c.foreground).child("Body text, regular"))
        .child(Button::new("type-control").label("Control label, medium").outline());
    page(cx)
        .child(page_header("Typography", "A dense desktop ramp in the system font. Each style fixes size, line height and weight together; set one with .text_style(..). Line heights sit on the 4 px grid.", "ui::Type", cx))
        .child(section("Ramp", None, specimen(cx).gap(px(0.)).py(px(8.)).children(rows), cx))
        .child(section("Weights", Some("Controls take tokens::CONTROL_WEIGHT, so a button's label stands apart from the text beside it."), specimen(cx).child(div().flex().gap(px(24.)).children(weights)).child(in_use), cx))
        .child(section("Colour of text", None, specimen(cx).gap(px(10.)).child(div().text_color(c.foreground).child("foreground: primary text")).child(div().text_color(c.muted_foreground).child("muted_foreground: descriptions, metadata, placeholders")).child(div().text_color(c.link).child("link: links in interface text")).child(div().text_color(c.link_hover).underline().child("link_hover: a link under the pointer")).child(div().text_color(c.danger).child("danger: errors")).child(div().flex().items_center().gap(px(12.)).child(div().text_color(c.foreground).child("Enabled label")).child(div().text_color(c.foreground).opacity(crate::tokens::DISABLED_OPACITY).child("Disabled label: the same text at 64%, with its control")).child(Button::new("type-disabled").label("Disabled").outline().disabled(true))).child(div().flex().child(div().px(px(3.)).rounded(radius::SM).bg(c.selection).text_color(c.selection_foreground).child("selection: selected text"))), cx))
        .child(section("Usage", None, code("div().text_style(Type::Small).text_color(c.muted_foreground)", cx), cx))
}

pub fn sizing(cx: &App) -> Div {
    let c = crate::colors(cx);
    let control_rows = Size::ALL.into_iter().map(|size| {
        story::row(
            &format!("{} {}px{}", size.name(), f32::from(size.height()), if size == Size::Md { "" } else { "" }),
            [
                Button::new(SharedString::from(format!("size-primary-{}", size.name())))
                    .label("Save")
                    .primary()
                    .with_size(size)
                    .into_any_element(),
                Button::new(SharedString::from(format!("size-outline-{}", size.name())))
                    .label("Options")
                    .icon("settings-2")
                    .outline()
                    .with_size(size)
                    .into_any_element(),
                Button::new(SharedString::from(format!("size-icon-{}", size.name())))
                    .icon("ellipsis")
                    .outline()
                    .with_size(size)
                    .tooltip("More")
                    .into_any_element(),
                Select::new(SharedString::from(format!("size-select-{}", size.name())))
                    .options(["Inbox", "Archive"])
                    .selected(Some(0))
                    .with_size(size)
                    .w(px(140.))
                    .into_any_element(),
                Segmented::new(SharedString::from(format!("size-seg-{}", size.name())))
                    .segments(["Read", "Write"])
                    .with_size(size)
                    .into_any_element(),
            ],
            cx,
        )
    });
    // States keep the size: the focus ring sits inside the control's box
    // and disabled only fades, so a row of mixed states still lines up.
    let state_rows = [Size::Xs, Size::Md, Size::Xl].into_iter().map(|size| {
        let id = |what: &str| SharedString::from(format!("size-st-{}-{what}", size.name()));
        story::row(
            &format!("{} states", size.name()),
            [
                Button::new(id("rest")).label("Rest").outline().with_size(size).into_any_element(),
                Button::new(id("hover"))
                    .label("Hover")
                    .outline()
                    .with_size(size)
                    .force_state(Some(crate::Interaction::Hover))
                    .into_any_element(),
                Button::new(id("pressed"))
                    .label("Pressed")
                    .outline()
                    .with_size(size)
                    .force_state(Some(crate::Interaction::Pressed))
                    .into_any_element(),
                Button::new(id("focus"))
                    .label("Focus")
                    .outline()
                    .with_size(size)
                    .force_state(Some(crate::Interaction::FocusVisible))
                    .into_any_element(),
                Button::new(id("primary-focus"))
                    .label("Primary focus")
                    .primary()
                    .with_size(size)
                    .force_state(Some(crate::Interaction::FocusVisible))
                    .into_any_element(),
                Button::new(id("disabled")).label("Disabled").outline().with_size(size).disabled(true).into_any_element(),
                Segmented::new(id("seg"))
                    .segments(["Read", "Write"])
                    .with_size(size)
                    .force_state(Some((1, crate::Interaction::FocusVisible)))
                    .into_any_element(),
            ],
            cx,
        )
    });
    let steps: [(&str, f32); 12] = [
        ("0.5", 2.),
        ("1", 4.),
        ("1.5", 6.),
        ("2", 8.),
        ("2.5", 10.),
        ("3", 12.),
        ("4", 16.),
        ("5", 20.),
        ("6", 24.),
        ("8", 32.),
        ("10", 40.),
        ("12", 48.),
    ];
    let spacing = steps.into_iter().map(|(name, value)| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(64.))
            .child(div().h(px(48.)).flex().items_end().child(div().w(px(value)).h(px(40.)).bg(c.accent.opacity(0.85))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .text_style(Type::Small)
                            .font_weight(crate::tokens::CONTROL_WEIGHT)
                            .text_color(c.foreground)
                            .child(format!("{value} px")),
                    )
                    .child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(format!("p_{}", name.replace('.', "p")))),
            )
    });
    let corner_rows =
        Size::ALL.into_iter().map(|size| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div().h(px(40.)).flex().items_center().child(
                        Button::new(SharedString::from(format!("corner-{}", size.name()))).label("Options").outline().with_size(size),
                    ),
                )
                .child(caption(format!("{} · radius {}", size.name(), f32::from(size.radius())), cx))
        });
    page(cx)
        .child(page_header("Sizing & spacing", "Controls come in five heights on the 4 px grid; one size fixes height, padding, gap, text and icon, so controls of a size line up in a row. Spacing is Tailwind's scale through gpui's own utilities.", "ui::Size", cx))
        .child(section("Control sizes", Some("md (28 px) is the default. Pane chrome uses sm; dialogs lg."), specimen(cx).children(control_rows), cx))
        .child(section("States at each size", Some("Focus draws inside the control's box and disabled only fades, so states never change a row's height or alignment."), specimen(cx).children(state_rows), cx))
        .child(section("Corners by size", Some("Each size fixes its corner: xs takes radius::SM, the rest radius::MD."), specimen(cx).child(div().flex().items_start().gap(px(24.)).children(corner_rows)), cx))
        .child(section("Spacing", Some("gpui's p_*, m_*, gap_* utilities, 4 px per step with half steps. Odd values (5, 7, 9, 14) move to the nearest step as code migrates."), specimen(cx).child(div().flex().items_end().gap(px(8.)).children(spacing)), cx))
        .child(section("Usage", None, code("Button::new(\"save\").label(\"Save\").primary().with_size(Size::Lg)\ndiv().flex().gap_2().px_3().py_1p5()", cx), cx))
}

pub fn elevation(cx: &App) -> Div {
    let c = crate::colors(cx);
    let radii = radius::ALL.into_iter().map(|(name, value)| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(72.)).rounded(value).bg(c.foreground.opacity(0.06)).border_1().border_color(c.input))
            .child(story::mono(&format!("radius::{}", name.to_uppercase()), cx))
            .child(caption(if name == "full" { "pill".to_owned() } else { format!("{}px", f32::from(value)) }, cx))
    });
    let shadows = Elevation::ALL.into_iter().map(|elevation| {
        let what = match elevation {
            Elevation::Sm => "Key caps, the current segment, tooltips",
            Elevation::Md => "Menus, popovers, toasts",
            Elevation::Lg => "Dialogs",
        };
        // Each level as the surface it serves, all one size so depth is
        // the only difference: the floating material, its edge, its lit
        // top rim and the level's shadow.
        let mut shadows = elevation.shadows();
        shadows.push(Elevation::rim(c.foreground, 0.06));
        let (label, r) = match elevation {
            Elevation::Sm => ("Tooltip", radius::MD),
            Elevation::Md => ("Menu", radius::LG),
            Elevation::Lg => ("Dialog", radius::XL),
        };
        // What each level holds, at one footprint.
        let body = match elevation {
            Elevation::Sm => div().flex().items_center().gap(px(8.)).text_color(c.foreground).child("Bold").child(Kbd::new("⌘B")),
            Elevation::Md => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .text_color(c.foreground)
                .child("Rename")
                .child("Copy link")
                .child(div().text_color(c.danger).child("Delete")),
            Elevation::Lg => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_style(Type::BodyStrong).text_color(c.foreground).child("Delete note?"))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .child(Button::new("elev-cancel").label("Cancel").outline().xsmall())
                        .child(Button::new("elev-delete").label("Delete").danger().xsmall()),
                ),
        };
        let surface = div()
            .w(px(200.))
            .h(px(96.))
            .p(px(12.))
            .rounded(r)
            .bg(c.floating())
            .border_1()
            .border_color(c.floating_edge())
            .shadow(shadows)
            .text_style(Type::Small)
            .text_color(c.muted_foreground)
            .child(body);
        let _ = label;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(surface)
            .child(div().mt(px(14.)).child(story::mono(&format!("Elevation::{elevation:?}"), cx)))
            .child(caption(what, cx))
    });
    let stage = div()
        .relative()
        .p(px(28.))
        .rounded(radius::LG)
        .bg(c.background)
        .border_1()
        .border_color(c.border)
        .child(div().relative().pt(px(24.)).flex().items_start().gap(px(48.)).children(shadows));
    page(cx)
        .child(page_header("Radius & elevation", "Five corner radii and three shadows. Larger surfaces take larger radii; the further a surface floats, the deeper its shadow.", "ui::radius, ui::Elevation", cx))
        .child(section("Radius", None, specimen(cx).child(div().flex().gap(px(24.)).children(radii)), cx))
        .child(section("Elevation", Some("Three levels, one size each here so only depth differs. Dark shadows only, falling below and pulled in at the sides, deeper and wider per level, with a lit rim along the top (Elevation::rim). Shown on the window's colour, the deepest layer they float over."), specimen(cx).p(px(0.)).child(stage), cx))
        .child(section("Corners", Some("One element owns a surface: fill, edge, corners and shadow. rounded_clip clips the content to the curve, so it can run square to the edge; radius::inside nests a shape's corners inside another's. The corner guard fails a check on a fill past a curve or a shadow cut by a clip."), specimen(cx).p(px(32.)).bg(c.background).child(corners(cx)), cx))
        .child(section("Focus ring", Some("Keyboard focus only. Controls and rows: a 2 px ring on their own edge with a 1 px gap of the window's colour inside (focus::inset_ring), so it reads on any fill and never covers a neighbour. Small parts (a checkbox's box, a switch): a 2 px ring 2 px outside (focus::ring)."), specimen(cx).child(div().flex().items_center().gap(px(24.)).child(Button::new("ring-demo").label("Outline").outline().force_state(Some(crate::Interaction::FocusVisible))).child(Button::new("ring-demo-primary").label("Primary").primary().force_state(Some(crate::Interaction::FocusVisible))).child(Button::new("ring-demo-ghost").icon("settings-2").ghost().force_state(Some(crate::Interaction::FocusVisible))).child(Checkbox::new("ring-check").label("Checkbox").checked(true).force_state(Some(crate::Interaction::FocusVisible)))), cx))
        .child(section("Usage", None, code("div().rounded_clip(radius::XL).bg(c.surface).border_1().border_color(c.border).elevation(Elevation::Md)\n    .child(div().h(px(36.)).bg(c.accent.opacity(0.18)))   // square, flush: the curve clips it\ndiv().p(px(4.)).rounded(radius::XL).child(div().rounded(radius::inside(radius::XL, px(4.))))\nDialog::new(\"popup\").unframed(px(20.))   // content that draws its own 20 px frame", cx), cx))
}

/// The corner rules (docs/design-system.md, Corners and shadows): content
/// clipped to its surface's curve, and corners nested inside a track.
fn corners(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let row =
        |label: &'static str, on: bool| div().h(px(30.)).px(px(12.)).flex().items_center().when(on, |d| d.bg(c.list_hover)).child(label);
    let clipped = div()
        .w(px(220.))
        .h(px(150.))
        .flex()
        .flex_col()
        .rounded_clip(radius::XL)
        .bg(c.surface)
        .border_1()
        .border_color(c.border)
        .elevation(Elevation::Md)
        .text_style(Type::Body)
        .text_color(c.foreground)
        .child(div().h(px(36.)).flex_none().bg(c.accent.opacity(0.18)))
        .child(row("Flush rows", false))
        .child(row("Hovered", true))
        .child(div().flex_1().bg(c.surface_sunken));
    let inset = px(4.);
    let nested = div()
        .p(inset)
        .flex()
        .gap(inset)
        .rounded(radius::XL)
        .bg(c.foreground.opacity(0.07))
        .child(
            div().h(px(32.)).w(px(96.)).rounded(radius::inside(radius::XL, inset)).bg(c.foreground.opacity(0.2)).elevation(Elevation::Sm),
        )
        .child(div().h(px(32.)).w(px(96.)));
    let labelled = |specimen: Div, name: &str, what: &'static str| {
        div().flex().flex_col().gap(px(10.)).child(specimen).child(story::mono(name, cx)).child(caption(what, cx))
    };
    div()
        .flex()
        .items_start()
        .gap(px(40.))
        .child(labelled(clipped, "rounded_clip(radius::XL)", "Square children, flush with the edge"))
        .child(labelled(nested, "radius::inside(radius::XL, px(4.))", "Concentric with the track"))
}

/// Icons the app uses most, as a sample of the set.
const SAMPLE: &[&str] = &[
    "search",
    "plus",
    "x",
    "check",
    "chevron-down",
    "chevron-right",
    "ellipsis",
    "settings-2",
    "file-text",
    "folder",
    "folder-open",
    "bookmark",
    "calendar-days",
    "clock-3",
    "tag",
    "link",
    "external-link",
    "copy",
    "trash",
    "pencil",
    "eye",
    "eye-off",
    "lock",
    "globe",
    "panel-left",
    "panel-right",
    "columns-2",
    "rows-2",
    "maximize-2",
    "minimize-2",
    "arrow-left",
    "arrow-right",
    "rotate-ccw",
    "refresh-cw",
    "download",
    "upload",
    "file-down",
    "star",
    "heart",
    "bell",
    "message-square",
    "terminal",
    "code",
    "book-open",
    "music",
    "piano",
    "image",
    "pen-tool",
    "network",
    "waypoints",
    "list-tree",
    "list-checks",
    "inbox",
    "archive",
    "funnel",
    "sliders-horizontal",
    "sun",
    "moon",
    "palette",
    "swatch-book",
];

pub fn icons(cx: &App) -> Div {
    let c = crate::colors(cx);
    // Each icon size on one tile, with the controls that pick it.
    let sizes = [
        (IconSize::Xs, "xs controls"),
        (IconSize::Sm, "sm controls"),
        (IconSize::Md, "md, lg and xl controls"),
        (IconSize::Lg, "outside controls: tiles, empty states"),
    ]
    .into_iter()
    .map(|(icon, used)| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w(px(132.))
            .child(
                div()
                    .size(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::MD)
                    .bg(c.foreground.opacity(0.06))
                    .border_1()
                    .border_color(c.border)
                    .child(Icon::new("file-text").size(icon).color(c.foreground)),
            )
            .child(story::mono(&format!("{} · {}px", icon.name(), f32::from(icon.px())), cx))
            .child(caption(used, cx).text_center())
    });
    let variants: [(&str, fn(Button) -> Button); 4] =
        [("Quiet", Button::quiet), ("Ghost", Button::ghost), ("Outline", Button::outline), ("Primary", Button::primary)];
    let in_controls = Size::ALL.into_iter().map(|size| {
        story::row(
            &format!("{} · {}px", size.name(), f32::from(size.height())),
            variants
                .iter()
                .enumerate()
                .map(|(i, (name, style))| {
                    style(
                        Button::new(SharedString::from(format!("icon-ctl-{}-{i}", size.name())))
                            .icon("folder-open")
                            .with_size(size)
                            .tooltip(*name),
                    )
                    .into_any_element()
                })
                .chain(std::iter::once(
                    Button::new(SharedString::from(format!("icon-ctl-{}-label", size.name())))
                        .label("Open")
                        .icon("folder-open")
                        .outline()
                        .with_size(size)
                        .into_any_element(),
                )),
            cx,
        )
    });
    let state_rows = [("Quiet", Variant::Quiet), ("Ghost", Variant::Ghost), ("Outline", Variant::Outline), ("Primary", Variant::Primary)]
        .into_iter()
        .map(|(name, variant)| {
            (
                name.to_owned(),
                super::actions::states_of(|state| {
                    Button::new(SharedString::from(format!("icon-st-{name}-{state}"))).icon("folder-open").variant(variant).tooltip("Open")
                }),
            )
        })
        .collect();
    let grid = SAMPLE.iter().map(|name| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .w(px(112.))
            .py(px(6.))
            .rounded(radius::MD)
            .child(Icon::new(name).color(c.foreground))
            .child(
                div()
                    .text_style(Type::Caption)
                    .text_color(c.muted_foreground)
                    .text_ellipsis()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .max_w(px(108.))
                    .child(name.to_string()),
            )
    });
    page(cx)
        .child(page_header("Icons", "Lucide, at one stroke weight (1.7 in the 24-unit box) and four sizes. Controls pick the size from their own; set one only for icons outside controls.", "ui::Icon", cx))
        .child(section("Sizes", Some("Four sizes; a control picks its own from its height."), specimen(cx).child(div().flex().gap(px(16.)).children(sizes)), cx))
        .child(section("In controls", Some("Quiet, ghost, outline and primary icon buttons at every size, and a labelled button: the icon follows the control. Quiet draws its icon in the muted colour until hovered, ghost in the text colour; both fill the same on hover."), specimen(cx).children(in_controls), cx))
        .child(section("States", Some("The icon takes its control's state: hover and press fill behind it, focus rings the control, disabled fades it, selected tints it in the accent."), specimen(cx).child(super::story::matrix(&super::actions::STATES, state_rows, px(64.), cx)), cx))
        .child(section("Common icons", Some("The full set is every Lucide icon by name; these are the ones the app uses most."), specimen(cx).child(div().flex().flex_wrap().gap(px(4.)).children(grid)), cx))
        .child(section("Usage", None, code("Icon::new(\"folder\").size(IconSize::Sm).color(c.muted_foreground)", cx), cx))
}
