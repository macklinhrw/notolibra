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
    description: Option<SharedString>,
    on_dismiss: Option<std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    id: Option<ElementId>,
    tone: Tone,
    icon: Option<&'static str>,
    actions: Vec<AnyElement>,
    dismiss_state: Option<crate::state::Interaction>,
    style: StyleRefinement,
}

impl Toast {
    pub fn new(message: impl Into<SharedString>) -> Toast {
        Toast {
            message: message.into(),
            description: None,
            on_dismiss: None,
            id: None,
            tone: Tone::Neutral,
            icon: None,
            actions: Vec::new(),
            dismiss_state: None,
            style: StyleRefinement::default(),
        }
    }

    /// A second, muted line under the message, which then reads as a
    /// title.
    pub fn description(mut self, description: impl Into<SharedString>) -> Toast {
        self.description = Some(description.into());
        self
    }

    /// A × at the end that dismisses it; `id` names the button.
    pub fn on_dismiss(mut self, id: impl Into<ElementId>, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Toast {
        self.id = Some(id.into());
        self.on_dismiss = Some(std::rc::Rc::new(handler));
        self
    }

    /// Draws the × in `state` (the gallery's static specimens).
    pub fn dismiss_state(mut self, state: Option<crate::state::Interaction>) -> Toast {
        self.dismiss_state = state;
        self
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
        // An informational toast takes the info colour, not the accent (in
        // Gruvbox the accent is the warning's yellow).
        let icon_color = match self.tone {
            Tone::Neutral => c.muted_foreground,
            Tone::Accent => c.info,
            tone => tone.solid(&c).0,
        };
        let titled = self.description.is_some();
        let dismiss = self.on_dismiss.zip(self.id).map(|(handler, id)| {
            crate::components::button::Button::new(id)
                .icon("x")
                .quiet()
                .small()
                .tooltip("Dismiss")
                .force_state(self.dismiss_state)
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        // One frame for every kind: a 16 px icon column, the message (a
        // medium title over a muted line when it has a description), then
        // actions and the ×, all on the first line's centre.
        let toast = div()
            .flex()
            .items_start()
            .gap(px(10.))
            .min_w(px(240.))
            .max_w(px(420.))
            .min_h(px(40.))
            .items_start()
            .pl(px(12.))
            .pr(px(if self.actions.is_empty() && dismiss.is_none() { 12. } else { 8. }))
            .py(px(8.))
            .rounded(radius::LG)
            .border_1()
            .border_color(c.floating_edge())
            .bg(c.floating())
            .shadow(crate::components::surface::lifted(Elevation::Md, &c))
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .occlude()
            .when_some(icon, |d, icon| {
                d.child(div().h(px(22.)).flex().items_center().flex_none().child(Icon::new(icon).size(IconSize::Md).color(icon_color)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(1.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().when(titled, |d| d.font_weight(FontWeight::SEMIBOLD)).child(self.message))
                    .when_some(self.description, |d, text| {
                        d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(text))
                    }),
            )
            .when(!self.actions.is_empty(), |d| {
                d.child(div().flex().flex_none().items_center().h(px(22.)).gap(px(4.)).children(self.actions))
            })
            .when_some(dismiss, |d, button| d.child(div().flex().flex_none().items_center().h(px(22.)).mr(px(-4.)).child(button)));
        crate::components::surface::floating(gpui_kit::base::StyledExt::refine_style(toast, &self.style), radius::LG)
    }
}
