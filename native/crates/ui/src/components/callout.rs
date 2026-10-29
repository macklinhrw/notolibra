//! An inline notice in the flow of a pane or dialog: a warning about the
//! system, an error that needs action, a tip. (A `Toast` floats over
//! content instead; a `Field` error belongs to one control.)
//!
//! ```ignore
//! Callout::new("Your Mac didn't show the last notification.").tone(Tone::Warning)
//!     .action(Button::new("settings").label("Open System Settings").small())
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::badge::Tone;
use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, IconSize, Type, radius};

#[derive(IntoElement)]
pub struct Callout {
    title: Option<SharedString>,
    message: SharedString,
    tone: Tone,
    icon: Option<&'static str>,
    actions: Vec<AnyElement>,
    flush: bool,
    style: StyleRefinement,
}

impl Callout {
    pub fn new(message: impl Into<SharedString>) -> Callout {
        Callout { title: None, message: message.into(), tone: Tone::Accent, icon: None, actions: Vec::new(), flush: false, style: StyleRefinement::default() }
    }

    /// A bold first line.
    pub fn title(mut self, title: impl Into<SharedString>) -> Callout {
        self.title = Some(title.into());
        self
    }

    pub fn tone(mut self, tone: Tone) -> Callout {
        self.tone = tone;
        self
    }

    pub fn icon(mut self, name: &'static str) -> Callout {
        self.icon = Some(name);
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Callout {
        self.actions.push(action.into_any_element());
        self
    }

    /// No corners or side edges: a band across a panel.
    pub fn flush(mut self) -> Callout {
        self.flush = true;
        self
    }
}

impl Styled for Callout {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Callout {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let color = if self.tone == Tone::Neutral { c.muted_foreground } else { self.tone.solid(&c).0 };
        let (fill, edge) = match self.tone {
            Tone::Warning => (c.warning_surface, c.warning_border),
            Tone::Neutral => (c.foreground.opacity(0.05), c.border),
            _ => (color.opacity(0.08), color.opacity(0.3)),
        };
        let icon = self.icon.unwrap_or(match self.tone {
            Tone::Neutral | Tone::Accent => "info",
            Tone::Success => "circle-check",
            Tone::Warning => "triangle-alert",
            Tone::Danger => "circle-alert",
        });
        let callout = div()
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(12.))
            .py(px(10.))
            .bg(fill)
            .when(!self.flush, |d| d.rounded(radius::LG).border_1().border_color(edge))
            .when(self.flush, |d| d.border_b_1().border_color(edge))
            .font_family(FONT)
            .text_style(Type::Small)
            .text_color(c.foreground)
            .child(div().flex_none().h(px(18.)).flex().items_center().child(Icon::new(icon).size(IconSize::Sm).color(color)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .child(div().flex().flex_col().when_some(self.title, |d, title| d.child(div().font_weight(FontWeight::SEMIBOLD).child(title))).child(self.message))
                    .when(!self.actions.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(self.actions))),
            );
        gpui_kit::base::StyledExt::refine_style(callout, &self.style)
    }
}
