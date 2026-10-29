//! A spinning loader: indeterminate progress in a control or a pane.

use std::time::Duration;

use gpui_kit::*;

use crate::tokens::IconSize;

#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: Pixels,
    color: Option<Hsla>,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>) -> Spinner {
        Spinner { id: id.into(), size: IconSize::Md.px(), color: None }
    }

    pub fn size(mut self, size: IconSize) -> Spinner {
        self.size = size.px();
        self
    }

    pub fn size_px(mut self, size: Pixels) -> Spinner {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Spinner {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(crate::colors(cx).muted_foreground);
        svg()
            .path("icons/loader-circle.svg")
            .size(self.size)
            .flex_none()
            .text_color(color)
            .with_animation(self.id, Animation::new(Duration::from_millis(900)).repeat(), |icon, delta| icon.with_transformation(Transformation::rotate(percentage(delta))))
    }
}
