//! A colour swatch to choose: a dot of the colour in a round button, ringed
//! when chosen (highlight colours, tag colours, ink).
//!
//! ```ignore
//! Swatch::new("yellow", yellow).tooltip("Yellow").selected(current == yellow).on_click(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::radius;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Swatch {
    id: ElementId,
    color: Hsla,
    selected: bool,
    tooltip: Option<SharedString>,
    on_click: Option<Handler>,
    style: StyleRefinement,
}

impl Swatch {
    pub fn new(id: impl Into<ElementId>, color: Hsla) -> Swatch {
        Swatch { id: id.into(), color, selected: false, tooltip: None, on_click: None, style: StyleRefinement::default() }
    }

    pub fn selected(mut self, selected: bool) -> Swatch {
        self.selected = selected;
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
        let ringed = crate::components::focus::visible(&focus, window);
        let swatch = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .when_some(self.tooltip.clone(), |d, name| d.accessibility_label(name))
            .relative()
            .flex_none()
            .size(px(30.))
            .rounded(radius::FULL)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .when(ringed, |d| d.child(crate::components::focus::ring(radius::FULL, c.ring)))
            .child(div().size(px(18.)).rounded(radius::FULL).bg(self.color).when(self.selected, |d| d.border_2().border_color(c.foreground)))
            .when_some(self.tooltip, |d, name| d.tooltip(crate::components::tooltip::tip(name)))
            .when_some(self.on_click, |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)));
        gpui_kit::base::StyledExt::refine_style(swatch, &self.style)
    }
}
