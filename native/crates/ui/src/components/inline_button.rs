//! A text button inside a line of text (T3 Code's inline approval actions,
//! upstream 67eebaca2 `ComposerPendingApprovalActions`): no box, 12 px
//! medium, underlined under the pointer. `Default` reads as the line's
//! main choice, `Muted` as the quieter one beside it.
//!
//! ```ignore
//! InlineButton::new("approve").label("Approve").on_click(..)
//! InlineButton::new("decline").label("Decline").muted().on_click(..)
//! ```

use gpui_kit::base::Button as BaseButton;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::components::tooltip::Tip;
use crate::tokens::{CONTROL_WEIGHT, Type, radius};

/// How strongly an [`InlineButton`] reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InlineTone {
    /// The text colour.
    #[default]
    Default,
    /// The muted colour, the text colour under the pointer.
    Muted,
    /// The danger colour.
    Danger,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct InlineButton {
    id: ElementId,
    label: SharedString,
    tone: InlineTone,
    icon: Option<SharedString>,
    trailing_icon: Option<SharedString>,
    tooltip: Option<Tip>,
    on_click: Option<ClickHandler>,
}

impl InlineButton {
    pub fn new(id: impl Into<ElementId>) -> InlineButton {
        InlineButton {
            id: id.into(),
            label: SharedString::default(),
            tone: InlineTone::Default,
            icon: None,
            trailing_icon: None,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> InlineButton {
        self.label = label.into();
        self
    }

    pub fn tone(mut self, tone: InlineTone) -> InlineButton {
        self.tone = tone;
        self
    }

    pub fn muted(self) -> InlineButton {
        self.tone(InlineTone::Muted)
    }

    /// A 12 px icon before the label.
    pub fn icon(mut self, name: &str) -> InlineButton {
        self.icon = Some(SharedString::from(name.to_owned()));
        self
    }

    /// A 12 px icon after the label (a menu's chevron).
    pub fn trailing_icon(mut self, name: &str) -> InlineButton {
        self.trailing_icon = Some(SharedString::from(name.to_owned()));
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> InlineButton {
        self.tooltip = Some(Tip::new(text));
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> InlineButton {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Its colour at rest and under the pointer.
    pub fn colors(tone: InlineTone, c: &crate::theme::Colors) -> (Hsla, Hsla) {
        match tone {
            InlineTone::Default => (c.foreground, c.foreground),
            InlineTone::Muted => (c.muted_foreground, c.foreground),
            InlineTone::Danger => (c.danger, c.danger),
        }
    }
}

impl RenderOnce for InlineButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let (rest, hover) = InlineButton::colors(self.tone, &c);
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ring = crate::components::focus::visible(&focus, window);
        let group: SharedString = format!("ui-inline-{:?}", self.id).into();
        let icon = |name: &SharedString| Icon::new(name).size_px(px(12.)).color(rest).group_hover(group.clone(), hover);
        let mut button = BaseButton::new(self.id.clone())
            .group(group.clone())
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(Type::Small.line_height())
            .text_size(Type::Small.size())
            .line_height(Type::Small.line_height())
            .font_weight(CONTROL_WEIGHT)
            .text_color(rest)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.text_color(hover).underline())
            .when_some(self.icon.as_ref(), |b, name| b.child(icon(name)))
            .child(self.label.clone())
            .when_some(self.trailing_icon.as_ref(), |b, name| b.child(icon(name)))
            .when(ring, |b| b.child(crate::components::focus::ring(radius::SM, c.ring).left(px(-4.)).right(px(-4.))));
        if let Some(tip) = self.tooltip {
            button = button.tooltip(move |window, cx| tip.build(window, cx));
        }
        if let Some(handler) = self.on_click {
            button = button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |event, window, cx| {
                if event.standard_click() {
                    handler(event, window, cx)
                }
            });
        }
        button
    }
}

#[cfg(test)]
mod tests {
    use super::{InlineButton, InlineTone};

    /// The muted tone rises to the text colour under the pointer; the
    /// default one is the text colour throughout.
    #[test]
    fn inline_tones() {
        let c = crate::theme::Colors::default();
        assert_eq!(InlineButton::colors(InlineTone::Muted, &c), (c.muted_foreground, c.foreground));
        assert_eq!(InlineButton::colors(InlineTone::Default, &c).0, c.foreground);
    }
}
