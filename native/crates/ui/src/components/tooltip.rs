//! Tooltips: a short label, and the shortcut that does the same, shown by
//! gpui's own hover tooltip (delay, hide on leave) in the theme's colours.
//!
//! ```ignore
//! Button::new("bold").icon("bold").tooltip_with(Tip::new("Bold").shortcut("⌘B"))
//! div().id("x").tooltip(ui::tip("Copy link"))
//! ```

use gpui_kit::*;

use crate::components::kbd::Kbd;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, Type, radius};

/// A tooltip's content.
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub text: SharedString,
    pub shortcut: Option<SharedString>,
    /// Muted lines under the text (a path, a hint).
    pub details: Vec<SharedString>,
}

impl gpui_kit::prelude::FluentBuilder for Tip {}

impl Tip {
    pub fn new(text: impl Into<SharedString>) -> Tip {
        Tip { text: text.into(), shortcut: None, details: Vec::new() }
    }

    /// A muted line under the text.
    pub fn detail(mut self, line: impl Into<SharedString>) -> Tip {
        self.details.push(line.into());
        self
    }

    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Tip {
        self.shortcut = Some(keys.into());
        self
    }

    /// The tooltip's view, for gpui's `.tooltip(..)`.
    pub fn build(&self, _: &mut Window, cx: &mut App) -> AnyView {
        let tip = self.clone();
        cx.new(|_| TooltipView(tip)).into()
    }
}

impl From<&str> for Tip {
    fn from(text: &str) -> Tip {
        Tip::new(SharedString::from(text.to_owned()))
    }
}

impl From<SharedString> for Tip {
    fn from(text: SharedString) -> Tip {
        Tip::new(text)
    }
}

impl From<String> for Tip {
    fn from(text: String) -> Tip {
        Tip::new(text)
    }
}

/// `.tooltip(tip("…"))` on any stateful element.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let tip = Tip::new(text);
    move |window, cx| tip.build(window, cx)
}

/// A tooltip with a shortcut, for `.tooltip(..)`.
pub fn tip_with(tip: Tip) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| tip.build(window, cx)
}

pub struct TooltipView(pub Tip);

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui places the view at the pointer; the margin keeps it off the cursor.
        div().pl(px(8.)).pt(px(10.)).child(crate::components::surface::floating(bubble(&self.0, cx), radius::MD))
    }
}

/// The tooltip's bubble, also drawn statically by the gallery.
pub fn bubble(tip: &Tip, cx: &App) -> Div {
    let c = crate::colors(cx);
    // One height whether or not a shortcut's cap is in it.
    let head = div()
        .flex()
        .items_center()
        .min_h(px(20.))
        .gap(px(8.))
        .child(div().min_w_0().child(tip.text.clone()))
        .children(tip.shortcut.clone().map(Kbd::new));
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .max_w(px(360.))
        .px(px(8.))
        .py(px(4.))
        .rounded(radius::MD)
        .border_1()
        .border_color(c.floating_edge())
        .bg(c.floating())
        // Solid and close to its trigger: a contact shadow and the lit rim.
        .shadow(crate::components::surface::lifted(Elevation::Sm, c))
        .font_family(FONT)
        .text_style(Type::Small)
        .text_color(c.foreground)
        .child(head)
        .children(
            tip.details
                .iter()
                .map(|line| div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(c.muted_foreground).child(line.clone())),
        )
}
