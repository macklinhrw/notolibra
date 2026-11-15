//! The gallery's page furniture: sections, specimen rows, state matrices
//! and code samples.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

/// The page's heading: the component's name, what it's for, and where its
/// code lives.
pub fn page_header(title: &str, summary: &str, code: &str, cx: &App) -> Div {
    let c = crate::colors(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pb(px(8.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(10.))
                .child(div().text_style(Type::Display).text_color(c.foreground).child(title.to_owned()))
                .when(!code.is_empty(), |d| d.child(mono(code, cx).text_color(c.muted_foreground))),
        )
        .child(div().max_w(px(640.)).text_style(Type::Large).text_color(c.muted_foreground).child(summary.to_owned()))
}

/// A titled section of a page.
pub fn section(title: &str, description: Option<&str>, content: impl IntoElement, cx: &App) -> Div {
    let c = crate::colors(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_style(Type::Title).text_color(c.foreground).child(title.to_owned()))
                .when_some(description, |d, text| {
                    d.child(div().max_w(px(640.)).text_style(Type::Small).text_color(c.muted_foreground).child(text.to_owned()))
                }),
        )
        .child(content)
}

/// A framed area for specimens, on the pane surface.
pub fn specimen(cx: &App) -> Div {
    let c = crate::colors(cx);
    div().flex().flex_col().gap(px(16.)).p(px(20.)).rounded(radius::LG).border_1().border_color(c.border).bg(c.surface)
}

/// A row of specimens with a label on the left.
pub fn row(label: &str, items: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let c = crate::colors(cx);
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(div().w(px(96.)).flex_none().text_style(Type::Small).text_color(c.muted_foreground).child(label.to_owned()))
        .child(div().flex().flex_wrap().items_center().gap(px(10.)).children(items))
}

/// A grid: `columns` across the top, one row per `(label, cells)`.
pub fn matrix(columns: &[&str], rows: Vec<(String, Vec<AnyElement>)>, column_width: Pixels, cx: &App) -> Div {
    let c = crate::colors(cx);
    let header =
        div().flex().gap(px(12.)).child(div().w(px(96.)).flex_none()).children(columns.iter().map(|name| {
            div().w(column_width).flex_none().text_style(Type::Caption).text_color(c.muted_foreground).child(name.to_string())
        }));
    div().flex().flex_col().gap(px(12.)).child(header).children(rows.into_iter().map(|(label, cells)| {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(96.)).flex_none().text_style(Type::Small).text_color(c.muted_foreground).child(label))
            .children(cells.into_iter().map(|cell| div().w(column_width).flex_none().flex().items_center().child(cell)))
    }))
}

/// Monospaced text.
pub fn mono(text: &str, cx: &App) -> Div {
    let c = crate::colors(cx);
    div().font_family("Menlo").text_size(px(12.)).line_height(px(18.)).text_color(c.foreground).child(text.to_owned())
}

/// A code sample, as the builder chain a caller writes: strings, types
/// and comments in the theme's colours.
pub fn code(text: &str, cx: &App) -> Div {
    let c = crate::colors(cx);
    div().flex().flex_col().p(px(14.)).rounded(radius::LG).bg(c.surface_sunken).border_1().border_color(c.border).children(
        text.lines().map(|line| {
            let line = if line.is_empty() { " " } else { line };
            div()
                .font_family("Menlo")
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(c.foreground)
                .whitespace_nowrap()
                .child(StyledText::new(line.to_owned()).with_highlights(highlights(line, c)))
        }),
    )
}

/// Ranges of `line` to colour: "strings", `// comments`, and Capitalised
/// names (types, variants).
fn highlights(line: &str, c: &crate::theme::Colors) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let style = |color: Hsla| HighlightStyle { color: Some(color), ..Default::default() };
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            out.push((i..bytes.len(), style(c.muted_foreground)));
            break;
        } else if b == b'"' {
            let end = line[i + 1..].find('"').map_or(bytes.len(), |e| i + 2 + e);
            out.push((i..end, style(c.success)));
            i = end;
        } else if b.is_ascii_uppercase() && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            let end = line[i..].find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).map_or(bytes.len(), |e| i + e);
            out.push((i..end, style(c.info)));
            i = end;
        } else {
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// A short caption under a specimen.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let c = crate::colors(cx);
    div().text_style(Type::Caption).text_color(c.muted_foreground).child(text.into())
}

/// The interface font, for page roots.
pub fn page(cx: &App) -> Div {
    let c = crate::colors(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .px(px(40.))
        .py(px(32.))
        .max_w(px(1080.))
        .font_family(FONT)
        .text_style(Type::Body)
        .text_color(c.foreground)
}

thread_local! {
    static PROBES: std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>> = Default::default();
}

/// `element`, its window bounds recorded under `name` as it's painted, so
/// the app's hidden check can click it (`probed`).
pub fn probe(name: &'static str, element: impl IntoElement) -> Div {
    div().relative().child(element).child(
        canvas(move |bounds, _, _| PROBES.with(|probes| probes.borrow_mut().insert(name, bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
    )
}

/// A probe that fills its container's width (sidebar rows).
pub fn probe_full(name: &'static str, element: impl IntoElement) -> Div {
    probe(name, element).w_full()
}

/// Where the probe `name` was last painted.
pub fn probed(name: &str) -> Option<Bounds<Pixels>> {
    PROBES.with(|probes| probes.borrow().get(name).copied())
}

/// Forgets every probe (a page change leaves the old page's behind).
pub fn clear_probes() {
    PROBES.with(|probes| probes.borrow_mut().clear());
}
