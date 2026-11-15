//! A choice tile: a radio choice shown as a card, a preview over its label
//! (a page colour, a typeface, a layout). Tiles sit in a row; the chosen
//! one takes an accent edge and tint.
//!
//! ```ignore
//! ChoiceTile::new("theme-sepia", "Sepia").preview(swatch).selected(sepia).on_click(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChoiceTile {
    id: ElementId,
    label: SharedString,
    preview: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    force: Option<Interaction>,
    on_click: Option<Handler>,
    style: StyleRefinement,
}

impl ChoiceTile {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> ChoiceTile {
        ChoiceTile {
            id: id.into(),
            label: label.into(),
            preview: None,
            selected: false,
            disabled: false,
            force: None,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn preview(mut self, preview: impl IntoElement) -> ChoiceTile {
        self.preview = Some(preview.into_any_element());
        self
    }

    pub fn selected(mut self, selected: bool) -> ChoiceTile {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> ChoiceTile {
        self.disabled = disabled;
        self
    }

    /// Shows `state` whatever the pointer and focus do (the gallery, checks).
    pub fn force_state(mut self, state: Option<Interaction>) -> ChoiceTile {
        self.force = state;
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
        let ringed = self.force == Some(Interaction::FocusVisible) || (!self.disabled && crate::components::focus::visible(&focus, window));
        let selected = self.selected;
        // November 4, 2026: every tile is a card (a faint lift of the text
        // colour inside a hairline), so the row reads as a set of choices;
        // the chosen one takes an accent edge over an accent tint and a full
        // label. Hover lifts the card; focus is the ring, 1 px outside.
        // Rounds 2026-11-04 (pass 2): the chosen tile also carries a check
        // badge in its corner, so chosen reads apart from focus at a glance;
        // pressing sinks the card (a dark top line), hover lifts it.
        let alpha_for = crate::components::checkbox::alpha_for;
        let rest_edge = alpha_for(c.foreground, c.surface, 0.12, 1.6);
        let lift_edge = alpha_for(c.foreground, c.surface, 0.26, 2.2);
        let (fill, edge) = match (selected, self.force) {
            (true, _) => (c.accent.opacity(0.1), c.accent),
            (false, Some(Interaction::Pressed)) => (c.foreground.opacity(0.18), lift_edge),
            (false, Some(Interaction::Hover)) => (c.foreground.opacity(0.1), lift_edge),
            (false, _) => (c.foreground.opacity(0.03), rest_edge),
        };
        let sink = BoxShadow {
            color: gpui_kit::black().opacity(0.3),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        };
        let (hover_fill, hover_edge, pressed_fill) = (c.foreground.opacity(0.1), lift_edge, c.foreground.opacity(0.18));
        let ink = crate::components::checkbox::ink_on(c.accent, &c);
        let badge = div()
            .absolute()
            // Inside the tile's corner, clear of the preview and the ring.
            .top(px(4.))
            .right(px(4.))
            .size(px(14.))
            .rounded_full()
            .bg(c.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(svg().path("bold-icons/check.svg").size(px(10.)).text_color(ink));
        let interactive = !self.disabled && !selected;
        let tile = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .disabled(self.disabled)
            .selected(selected)
            .accessibility_label(self.label.clone())
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .p(px(8.))
            .rounded(radius::LG)
            .border_1()
            .border_color(edge)
            .bg(fill)
            .when(self.force == Some(Interaction::Pressed) && !selected, |d| d.shadow(vec![sink.clone()]))
            .when(interactive, |d| {
                d.hover(move |s| s.bg(hover_fill).border_color(hover_edge)).active(move |s| s.bg(pressed_fill).shadow(vec![sink]))
            })
            .font_family(FONT)
            .text_style(Type::Caption)
            .text_color(if selected { c.foreground } else { c.muted_foreground })
            .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
            .when(!self.disabled, |d| d.cursor_pointer())
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY).when(selected, |d| d.border_color(c.accent.opacity(0.35))))
            .when(ringed, |d| d.child(crate::components::focus::ring(radius::LG, c.ring)))
            .when(selected, |d| d.child(badge))
            .children(self.preview)
            .child(div().truncate().max_w_full().child(self.label))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| {
                d.on_click(move |event, window, cx| handler(event, window, cx))
            });
        gpui_kit::base::StyledExt::refine_style(tile, &self.style)
    }
}
