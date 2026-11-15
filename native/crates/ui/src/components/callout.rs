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
        Callout {
            title: None,
            message: message.into(),
            tone: Tone::Accent,
            icon: None,
            actions: Vec::new(),
            flush: false,
            style: StyleRefinement::default(),
        }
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
        // The tone mixed into the surface (not a translucent wash), so the
        // tint stays clean over any fill; the edge is the tone at a third.
        let (fill, edge) = match self.tone {
            Tone::Warning => (c.warning_surface, c.warning_border),
            Tone::Neutral => (crate::mix(c.surface, c.foreground, 0.04), c.foreground.opacity(0.16)),
            // Severity orders the strength: info and success quiet, danger loudest.
            Tone::Danger => (crate::mix(c.surface, color, 0.18), color.opacity(0.52)),
            Tone::Success => (crate::mix(c.surface, color, 0.11), color.opacity(0.32)),
            _ => (crate::mix(c.surface, color, 0.09), color.opacity(0.3)),
        };
        let icon = self.icon.unwrap_or(match self.tone {
            Tone::Neutral | Tone::Accent => "info",
            Tone::Success => "circle-check",
            Tone::Warning => "triangle-alert",
            Tone::Danger => "circle-alert",
        });
        let titled = self.title.is_some();
        // A one-line notice keeps its actions at its end; a titled one
        // stacks them under the text.
        let trailing = !titled && !self.actions.is_empty();
        let line = Type::Body.line_height();
        let actions =
            (!self.actions.is_empty()).then(|| div().flex().flex_none().flex_wrap().items_center().gap(px(6.)).children(self.actions));
        let (stacked, trailing_actions) = if trailing { (None, actions) } else { (actions, None) };
        let callout = div()
            .flex()
            .when(!trailing, |d| d.items_start())
            .when(trailing, |d| d.items_center())
            .gap(px(10.))
            .px(px(12.))
            .py(px(10.))
            .bg(fill)
            .when(!self.flush, |d| d.rounded(radius::LG).border_1().border_color(edge))
            .when(self.flush, |d| d.border_b_1().border_color(edge))
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .child(div().flex_none().h(line).flex().items_center().child(Icon::new(icon).size(IconSize::Md).color(color)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when_some(self.title, |d, title| {
                                d.child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(self.tone != Tone::Neutral, |d| d.text_color(crate::mix(color, c.foreground, 0.35)))
                                        .child(title),
                                )
                            })
                            .child(div().when(titled, |d| d.text_color(c.muted_foreground)).child(self.message)),
                    )
                    .children(stacked),
            )
            .when_some(trailing_actions, |d, actions| d.child(actions));
        gpui_kit::base::StyledExt::refine_style(callout, &self.style)
    }
}
