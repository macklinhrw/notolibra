//! A colour swatch to choose: a dot of the colour in a round button, ringed
//! in the text colour when chosen (highlight colours, tag colours, ink).
//!
//! ```ignore
//! Swatch::new("yellow", yellow).tooltip("Yellow").selected(current == yellow).on_click(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::Interaction;
use crate::tokens::radius;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Swatch {
    id: ElementId,
    color: Hsla,
    selected: bool,
    disabled: bool,
    force: Option<Interaction>,
    tooltip: Option<SharedString>,
    on_click: Option<Handler>,
    style: StyleRefinement,
}

impl Swatch {
    pub fn new(id: impl Into<ElementId>, color: Hsla) -> Swatch {
        Swatch {
            id: id.into(),
            color,
            selected: false,
            disabled: false,
            force: None,
            tooltip: None,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn selected(mut self, selected: bool) -> Swatch {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Swatch {
        self.disabled = disabled;
        self
    }

    /// Shows `state` whatever the pointer and focus do (the gallery, checks).
    pub fn force_state(mut self, state: Option<Interaction>) -> Swatch {
        self.force = state;
        self
    }

    /// The colour's name.
    pub fn tooltip(mut self, name: impl Into<SharedString>) -> Swatch {
        self.tooltip = Some(name.into());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Swatch {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for Swatch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Swatch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = self.force == Some(Interaction::FocusVisible) || (!self.disabled && crate::components::focus::visible(&focus, window));
        // November 4, 2026: an 18 px dot with a hairline of the text colour
        // inside its edge (dark colours on a dark surface keep their shape)
        // in a 28 px round button that fills on hover. The chosen colour is
        // ringed in the text colour 2 px off the dot, so the ring never
        // takes the dot's own colour.
        // Hover fills the button; pressing keeps the fill and shrinks the dot
        // 2 px, so the two read apart. The chosen ring is the text colour
        // lifted to 7:1 on the surface (themes whose text is soft).
        let hover = c.foreground.opacity(0.1);
        // Pressing darkens the plate (it sinks) where hover lightens it.
        let pressed = gpui_kit::black().opacity(0.24);
        let bg = match self.force {
            Some(Interaction::Hover) => Some(hover),
            Some(Interaction::Pressed) => Some(pressed),
            _ => None,
        };
        let size = if self.force == Some(Interaction::Pressed) { 16. } else { 18. };
        let ring = crate::tint::lift_to_contrast(c.foreground, c.surface, 7.);
        let edge = BoxShadow {
            color: c.foreground.opacity(0.5),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: true,
        };
        let reach = (26. - size) / 2.;
        let dot = div()
            .relative()
            .size(px(size))
            .rounded(radius::FULL)
            .bg(self.color)
            .shadow(vec![edge])
            .border_1()
            .border_color(c.foreground.opacity(0.35))
            .when(self.selected, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-reach))
                        .left(px(-reach))
                        .right(px(-reach))
                        .bottom(px(-reach))
                        .rounded(radius::FULL)
                        .border_2()
                        .border_color(ring),
                )
            });
        let swatch = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .disabled(self.disabled)
            .selected(self.selected)
            .when_some(self.tooltip.clone(), |d, name| d.accessibility_label(name))
            .relative()
            .flex_none()
            .size(px(28.))
            .rounded(radius::FULL)
            .flex()
            .items_center()
            .justify_center()
            .when_some(bg, |d, bg| d.bg(bg))
            .when(!self.disabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            // Focus: a 2 px ring 2 px outside the 28 px button (32 px across), clear
            // of the chosen ring (26 px) by a pixel of the surface.
            .when(ringed, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .left(px(-2.))
                        .right(px(-2.))
                        .bottom(px(-2.))
                        .rounded(radius::FULL)
                        .border_2()
                        .border_color(c.ring),
                )
            })
            .child(dot)
            .when_some(self.tooltip, |d, name| d.tooltip(crate::components::tooltip::tip(name)))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| {
                d.on_click(move |event, window, cx| handler(event, window, cx))
            });
        gpui_kit::base::StyledExt::refine_style(swatch, &self.style)
    }
}
