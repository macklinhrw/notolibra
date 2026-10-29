//! A disclosure: a chevron and a label that show or hide what follows (a
//! preview, advanced options, a group of results). The caller owns whether
//! it's open and draws the content when it is.
//!
//! ```ignore
//! Disclosure::new("preview", "Template preview").open(self.open).on_toggle(cx.listener(|this, open: &bool, _, cx| ..))
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{IconSize, Type, radius};

type Handler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Disclosure {
    id: ElementId,
    label: SharedString,
    open: bool,
    detail: Option<SharedString>,
    on_toggle: Option<Handler>,
    heading: bool,
    style: StyleRefinement,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Disclosure {
        Disclosure { id: id.into(), label: label.into(), open: false, detail: None, on_toggle: None, heading: false, style: StyleRefinement::default() }
    }

    /// A section's heading (a page's Properties, a panel's group): the
    /// title size, semibold.
    pub fn heading(mut self) -> Disclosure {
        self.heading = true;
        self
    }

    pub fn open(mut self, open: bool) -> Disclosure {
        self.open = open;
        self
    }

    /// Muted text after the label (a count).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Disclosure {
        self.detail = Some(detail.into());
        self
    }

    /// The next state when activated.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Disclosure {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl Styled for Disclosure {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Disclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let open = self.open;
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = crate::components::focus::visible(&focus, window);
        let row = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .justify_start()
            .gap(px(4.))
            .h(px(if self.heading { 30. } else { 24. }))
            .pr(px(6.))
            .rounded(radius::MD)
            .text_style(if self.heading { Type::Title } else { Type::Body })
            .when(self.heading, |d| d.font_weight(FontWeight::SEMIBOLD))
            .text_color(c.foreground)
            .cursor_pointer()
            .hover(move |s| s.text_color(c.hover_foreground))
            .when(ringed, |d| d.relative().child(crate::components::focus::ring(radius::MD, c.ring)))
            .child(Icon::new(if open { "chevron-down" } else { "chevron-right" }).size(IconSize::Sm).color(c.muted_foreground))
            .child(self.label)
            .when_some(self.detail, |d, detail| d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(detail)))
            .when_some(self.on_toggle, |d, handler| d.on_click(move |_, window, cx| handler(&!open, window, cx)));
        gpui_kit::base::StyledExt::refine_style(row, &self.style)
    }
}
