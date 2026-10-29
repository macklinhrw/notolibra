//! Foundations: the tokens themselves.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;


use super::story::{self, caption, code, page, page_header, section, specimen};
use crate::components::*;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, IconSize, Size, Type, radius};

pub fn colour(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let swatch = |name: &'static str, color: Hsla, what: &'static str| {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w(px(180.))
            .child(div().h(px(56.)).rounded_clip(radius::LG).border_1().border_color(c.border).bg(c.background).child(div().size_full().bg(color)))
            .child(story::mono(name, cx))
            .child(caption(what, cx))
            .child(caption(hex(color), cx))
    };
    page(cx)
        .child(page_header("Colour", "Semantic roles: components read these, never a palette. The app maps the vault's theme to them in one place (app_theme.rs), so every theme gets every component right.", "ui::colors(cx)", cx))
        .child(section("Roles", Some("Each swatch is drawn over the window colour, so translucent roles show as they're used."), specimen(cx).child(div().flex().flex_wrap().gap(px(20.)).children(c.roles().into_iter().map(|(name, color, what)| swatch(name, color, what)))), cx))
        .child(section("Usage", None, code("let c = ui::colors(cx);\ndiv().bg(c.surface).border_1().border_color(c.border).text_color(c.muted_foreground)", cx), cx))
}

fn hex(color: Hsla) -> String {
    let rgb = color.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    if rgb.a >= 0.999 { format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b)) } else { format!("#{:02x}{:02x}{:02x} · {:.0}%", byte(rgb.r), byte(rgb.g), byte(rgb.b), rgb.a * 100.) }
}

pub fn typography(cx: &App) -> Div {
    let c = crate::colors(cx);
    let rows = Type::ALL.into_iter().map(|style| {
        div()
            .flex()
            .items_baseline()
            .gap(px(24.))
            .py(px(10.))
            .border_b_1()
            .border_color(c.border)
            .child(div().w(px(150.)).flex_none().flex().flex_col().child(story::mono(&format!("Type::{style:?}"), cx)).child(caption(format!("{} / {} · {}", f32::from(style.size()), f32::from(style.line_height()), if style.weight() == FontWeight::NORMAL { "regular" } else { "semibold" }), cx)))
            .child(div().text_style(style).text_color(c.foreground).child("Notes that link themselves together"))
    });
    page(cx)
        .child(page_header("Typography", "A dense desktop ramp in the system font. Each style fixes size, line height and weight together; set one with .text_style(..).", "ui::Type", cx))
        .child(section("Ramp", None, specimen(cx).gap(px(0.)).children(rows), cx))
        .child(section("Colour of text", None, specimen(cx).child(div().text_color(c.foreground).child("foreground: primary text")).child(div().text_color(c.muted_foreground).child("muted_foreground: descriptions, metadata, placeholders")).child(div().text_color(c.link).child("link: links in interface text")).child(div().text_color(c.danger).child("danger: errors")), cx))
        .child(section("Usage", None, code("div().text_style(Type::Small).text_color(c.muted_foreground)", cx), cx))
}

pub fn sizing(cx: &App) -> Div {
    let c = crate::colors(cx);
    let control_rows = Size::ALL.into_iter().map(|size| {
        story::row(
            &format!("{} · {}px", size.name(), f32::from(size.height())),
            [
                Button::new(SharedString::from(format!("size-primary-{}", size.name()))).label("Save").primary().with_size(size).into_any_element(),
                Button::new(SharedString::from(format!("size-outline-{}", size.name()))).label("Options").icon("settings-2").outline().with_size(size).into_any_element(),
                Button::new(SharedString::from(format!("size-icon-{}", size.name()))).icon("ellipsis").outline().with_size(size).tooltip("More").into_any_element(),
                Select::new(SharedString::from(format!("size-select-{}", size.name()))).options(["Inbox", "Archive"]).selected(Some(0)).with_size(size).w(px(140.)).into_any_element(),
                Segmented::new(SharedString::from(format!("size-seg-{}", size.name()))).segments(["Read", "Write"]).with_size(size).into_any_element(),
            ],
            cx,
        )
    });
    let steps: [(&str, f32); 12] = [("0.5", 2.), ("1", 4.), ("1.5", 6.), ("2", 8.), ("2.5", 10.), ("3", 12.), ("4", 16.), ("5", 20.), ("6", 24.), ("8", 32.), ("10", 40.), ("12", 48.)];
    let spacing = steps.into_iter().map(|(name, value)| div().flex().items_center().gap(px(12.)).child(div().w(px(110.)).child(story::mono(&format!("p_{} · {value}px", name.replace('.', "p")), cx))).child(div().h(px(12.)).w(px(value)).rounded(px(2.)).bg(c.accent)));
    page(cx)
        .child(page_header("Sizing & spacing", "Controls come in five heights on the 4 px grid; one size fixes height, padding, gap, text and icon, so controls of a size line up in a row. Spacing is Tailwind's scale through gpui's own utilities.", "ui::Size", cx))
        .child(section("Control sizes", Some("md (28 px) is the default. Pane chrome uses sm; dialogs lg."), specimen(cx).children(control_rows), cx))
        .child(section("Spacing", Some("gpui's p_*, m_*, gap_* utilities, 4 px per step with half steps. Odd values (5, 7, 9, 14) move to the nearest step as code migrates."), specimen(cx).gap(px(8.)).children(spacing), cx))
        .child(section("Usage", None, code("Button::new(\"save\").label(\"Save\").primary().with_size(Size::Lg)\ndiv().flex().gap_2().px_3().py_1p5()", cx), cx))
}

pub fn elevation(cx: &App) -> Div {
    let c = crate::colors(cx);
    let radii = radius::ALL.into_iter().map(|(name, value)| div().flex().flex_col().items_center().gap(px(8.)).child(div().size(px(72.)).rounded(value).bg(c.surface_sunken).border_1().border_color(c.input)).child(story::mono(&format!("radius::{}", name.to_uppercase()), cx)).child(caption(if name == "full" { "pill".to_owned() } else { format!("{}px", f32::from(value)) }, cx)));
    let shadows = Elevation::ALL.into_iter().map(|elevation| {
        let what = match elevation {
            Elevation::Sm => "Raised cards, the current segment",
            Elevation::Md => "Menus, popovers, tooltips",
            Elevation::Lg => "Dialogs",
        };
        div().flex().flex_col().gap(px(10.)).child(div().w(px(200.)).h(px(110.)).rounded(radius::LG).bg(c.surface).border_1().border_color(c.border).elevation(elevation)).child(story::mono(&format!("Elevation::{elevation:?}"), cx)).child(caption(what, cx))
    });
    page(cx)
        .child(page_header("Radius & elevation", "Five corner radii and three shadows. Larger surfaces take larger radii; the further a surface floats, the deeper its shadow.", "ui::radius, ui::Elevation", cx))
        .child(section("Radius", None, specimen(cx).child(div().flex().gap(px(24.)).children(radii)), cx))
        .child(section("Elevation", None, specimen(cx).p(px(32.)).bg(c.background).child(div().flex().gap(px(40.)).children(shadows)), cx))
        .child(section("Corners", Some("One element owns a surface: fill, edge, corners and shadow. rounded_clip clips the content to the curve, so it can run square to the edge; radius::inside nests a shape's corners inside another's. The corner guard fails a check on a fill past a curve or a shadow cut by a clip."), specimen(cx).p(px(32.)).bg(c.background).child(corners(cx)), cx))
        .child(section("Usage", None, code("div().rounded_clip(radius::XL).bg(c.surface).border_1().border_color(c.border).elevation(Elevation::Md)\n    .child(div().h(px(36.)).bg(c.accent.opacity(0.18)))   // square, flush: the curve clips it\ndiv().p(px(4.)).rounded(radius::XL).child(div().rounded(radius::inside(radius::XL, px(4.))))\nDialog::new(\"popup\").unframed(px(20.))   // content that draws its own 20 px frame", cx), cx))
        .child(section("Focus ring", Some("A 2 px outline in the ring colour, 1 px outside the control, on keyboard focus only. It follows the control's corners, shows on any fill, and takes no room."), specimen(cx).child(div().flex().gap(px(24.)).child(Button::new("ring-demo").label("Focused").outline().force_state(Some(crate::Interaction::FocusVisible))).child(Checkbox::new("ring-check").label("Focused").checked(true).force_state(Some(crate::Interaction::FocusVisible)))), cx))
}

/// The corner rules (docs/design-system.md, Corners and shadows): content
/// clipped to its surface's curve, and corners nested inside a track.
fn corners(cx: &App) -> Div {
    let c = *crate::colors(cx);
    let row = |label: &'static str, on: bool| div().h(px(30.)).px(px(12.)).flex().items_center().when(on, |d| d.bg(c.list_hover)).child(label);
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
        .child(div().h(px(32.)).w(px(96.)).rounded(radius::inside(radius::XL, inset)).bg(c.surface).elevation(Elevation::Sm))
        .child(div().h(px(32.)).w(px(96.)));
    let labelled = |specimen: Div, name: &str, what: &'static str| div().flex().flex_col().gap(px(10.)).child(specimen).child(story::mono(name, cx)).child(caption(what, cx));
    div()
        .flex()
        .items_start()
        .gap(px(40.))
        .child(labelled(clipped, "rounded_clip(radius::XL)", "Square children, flush with the edge"))
        .child(labelled(nested, "radius::inside(radius::XL, px(4.))", "Concentric with the track"))
}

/// Icons the app uses most, as a sample of the set.
const SAMPLE: &[&str] = &[
    "search", "plus", "x", "check", "chevron-down", "chevron-right", "ellipsis", "settings-2", "file-text", "folder", "folder-open", "bookmark", "calendar-days", "clock-3", "tag", "link", "external-link", "copy", "trash", "pencil", "eye", "eye-off", "lock", "globe", "panel-left", "panel-right", "columns-2", "rows-2", "maximize-2", "minimize-2", "arrow-left", "arrow-right", "rotate-ccw", "refresh-cw", "download", "upload", "file-down", "star", "heart", "bell", "message-square", "terminal", "code", "book-open", "music", "piano", "image", "pen-tool", "network", "waypoints", "list-tree", "list-checks", "inbox", "archive", "filter", "sliders-horizontal", "sun", "moon", "palette", "swatch-book",
];

pub fn icons(cx: &App) -> Div {
    let c = crate::colors(cx);
    let sizes = IconSize::ALL.into_iter().map(|size| div().flex().flex_col().items_center().gap(px(8.)).child(div().size(px(40.)).flex().items_center().justify_center().rounded(radius::MD).bg(c.surface_sunken).child(Icon::new("file-text").size(size).color(c.foreground))).child(story::mono(&format!("{} · {}px", size.name(), f32::from(size.px())), cx)));
    let grid = SAMPLE.iter().map(|name| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(96.))
            .py(px(10.))
            .rounded(radius::MD)
            .child(Icon::new(name).color(c.foreground))
            .child(div().text_style(Type::Caption).text_color(c.muted_foreground).text_ellipsis().overflow_hidden().whitespace_nowrap().max_w(px(88.)).child(name.to_string()))
    });
    page(cx)
        .child(page_header("Icons", "Lucide, at one stroke weight (1.7 in the 24-unit box) and four sizes. Controls pick the size from their own; set one only for icons outside controls.", "ui::Icon", cx))
        .child(section("Sizes", None, specimen(cx).child(div().flex().gap(px(24.)).children(sizes)), cx))
        .child(section("Common icons", Some("The full set is every Lucide icon by name; these are the ones the app uses most."), specimen(cx).child(div().flex().flex_wrap().gap(px(4.)).children(grid)), cx))
        .child(section("Usage", None, code("Icon::new(\"folder\").size(IconSize::Sm).color(c.muted_foreground)", cx), cx))
}
