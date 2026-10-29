//! A choice tile: a radio choice shown as a card, a preview over its label
//! (a page colour, a typeface, a layout). Tiles sit in a row; the chosen
//! one is outlined in the accent.
//!
//! ```ignore
//! ChoiceTile::new("theme-sepia", "Sepia").preview(swatch).selected(sepia).on_click(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChoiceTile {
    id: ElementId,
    label: SharedString,
    preview: Option<AnyElement>,
    selected: bool,
    on_click: Option<Handler>,
    style: StyleRefinement,
}

impl ChoiceTile {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> ChoiceTile {
        ChoiceTile { id: id.into(), label: label.into(), preview: None, selected: false, on_click: None, style: StyleRefinement::default() }
    }

    pub fn preview(mut self, preview: impl IntoElement) -> ChoiceTile {
        self.preview = Some(preview.into_any_element());
        self
    }

    pub fn selected(mut self, selected: bool) -> ChoiceTile {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> ChoiceTile {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for ChoiceTile {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ChoiceTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = crate::components::focus::visible(&focus, window);
        let selected = self.selected;
        let tile = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .py(px(8.))
            .px(px(2.))
            .rounded(radius::LG)
            .border_1()
            .border_color(if selected { c.accent } else { gpui_kit::transparent_black() })
            .when(selected, |d| d.bg(c.surface_sunken))
            .when(!selected, |d| d.hover(move |s| s.bg(c.hover)))
            .font_family(FONT)
            .text_style(Type::Caption)
            .text_color(if selected { c.foreground } else { c.muted_foreground })
            .cursor_pointer()
            .when(ringed, |d| d.child(crate::components::focus::ring(radius::LG, c.ring)))
            .children(self.preview)
            .child(div().truncate().max_w_full().child(self.label))
            .when_some(self.on_click, |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)));
        gpui_kit::base::StyledExt::refine_style(tile, &self.style)
    }
}
