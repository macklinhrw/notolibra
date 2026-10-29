//! A short notice about something that just happened ("Saved to Inbox",
//! "Couldn't reach the server"), floating over the content with an
//! optional action. The caller places it and decides how long it stays.
//!
//! ```ignore
//! Toast::new("Page saved to Saved pages").tone(Tone::Success).action(Button::new("open").label("Open").link())
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::badge::Tone;
use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, IconSize, Type, radius};

#[derive(IntoElement)]
pub struct Toast {
    message: SharedString,
    tone: Tone,
    icon: Option<&'static str>,
    actions: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Toast {
    pub fn new(message: impl Into<SharedString>) -> Toast {
        Toast { message: message.into(), tone: Tone::Neutral, icon: None, actions: Vec::new(), style: StyleRefinement::default() }
    }

    /// The notice's kind: its icon's colour (and a default icon).
    pub fn tone(mut self, tone: Tone) -> Toast {
        self.tone = tone;
        self
    }

    pub fn icon(mut self, name: &'static str) -> Toast {
        self.icon = Some(name);
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Toast {
        self.actions.push(action.into_any_element());
        self
    }
}

impl Styled for Toast {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Toast {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let icon = self.icon.or(match self.tone {
            Tone::Neutral => None,
            Tone::Accent => Some("info"),
            Tone::Success => Some("circle-check"),
            Tone::Warning => Some("triangle-alert"),
            Tone::Danger => Some("circle-alert"),
        });
        let icon_color = if self.tone == Tone::Neutral { c.muted_foreground } else { self.tone.solid(&c).0 };
        let toast = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .max_w(px(480.))
            .min_h(px(32.))
            .pl(px(12.))
            .pr(px(if self.actions.is_empty() { 12. } else { 6. }))
            .py(px(6.))
            .rounded(radius::LG)
            .border_1()
            .border_color(c.floating_edge())
            .bg(c.floating())
            .elevation(Elevation::Md)
            .font_family(FONT)
            .text_style(Type::Small)
            .text_color(c.foreground)
            .occlude()
            .when_some(icon, |d, icon| d.child(Icon::new(icon).size(IconSize::Sm).color(icon_color)))
            .child(div().flex_1().min_w_0().child(self.message))
            .when(!self.actions.is_empty(), |d| d.child(div().flex().flex_none().gap(px(4.)).children(self.actions)));
        crate::components::surface::floating(gpui_kit::base::StyledExt::refine_style(toast, &self.style), radius::LG)
    }
}
