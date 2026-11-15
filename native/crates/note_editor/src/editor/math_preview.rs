//! `mathEditPreview`'s popup (`.cm-tooltip.math-edit-preview` in
//! src/math/math.css): the formula being edited, typeset above the caret.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point,
    Style, Styled, Window, anchored, deferred, div, point, px, size,
};
use gpui_kit::gpui;
use std::sync::Arc;

use super::math::MathLayout;
use crate::appearance::Colors;
use note_model::palette::Var;

/// The popup with its bottom-left 4px above `caret` (the caret's top),
/// flipping below when there is no room (`above: true, strictSide: false`).
pub fn render(layout: Arc<MathLayout>, c: &Colors, caret: Point<Pixels>) -> AnyElement {
    // `padding: 12px 16px; max-width: min(600px, 80vw); max-height: 220px`.
    let width = layout.width.min(px(600. - 32.));
    let height = (layout.ascent + layout.descent).min(px(220. - 24.));
    let formula = div().w(width).h(height).child(MathElement { layout, width, height });
    // `pointer-events: none`: no hitbox, clicks pass through.
    let popup =
        div().px(px(16.)).py(px(12.)).bg(c[Var::Pane]).border_1().border_color(c[Var::Border]).rounded(px(8.)).shadow_lg().child(formula);
    let total = size(width + px(34.), height + px(26.));
    deferred(anchored().position(point(caret.x, caret.y - total.height - px(4.))).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(1)
        .into_any_element()
}

/// Paints a laid-out formula in its box (baseline at `ascent` from the top).
struct MathElement {
    layout: Arc<MathLayout>,
    width: Pixels,
    height: Pixels,
}

impl IntoElement for MathElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for MathElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = self.width.into();
        style.size.height = self.height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            super::math::paint(&self.layout, point(bounds.left(), bounds.top() + self.layout.ascent), window);
        });
    }
}
