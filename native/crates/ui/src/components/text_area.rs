//! A multi-line text field: gpui-component's `Textarea` (the caller's
//! `TextareaState`, which grows or scrolls) in the same frame as
//! [`TextField`](crate::TextField): edge, focus wash, invalid state.
//!
//! ```ignore
//! let note = cx.new(|cx| TextareaState::new(window, cx).placeholder("Add a note…"));
//! TextArea::new(&note).min_h(px(58.))
//! ```

use gpui_kit::component::input::Textarea;
/// The text and its editing state, which the caller keeps (`cx.new(|cx| TextareaState::new(window, cx))`).
pub use gpui_kit::component::input::TextareaState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    invalid: bool,
    disabled: bool,
    rows: Option<Pixels>,
    bare: bool,
    text_px: Option<Pixels>,
    force: Option<Interaction>,
    style: StyleRefinement,
}

impl TextArea {
    pub fn new(state: &Entity<TextareaState>) -> TextArea {
        TextArea {
            state: state.clone(),
            invalid: false,
            disabled: false,
            rows: None,
            bare: false,
            text_px: None,
            force: None,
            style: StyleRefinement::default(),
        }
    }

    /// The text's height (it scrolls beyond it).
    pub fn height(mut self, height: Pixels) -> TextArea {
        self.rows = Some(height);
        self
    }

    /// No frame: the text alone, inside a surface that is the field (a
    /// composer, an editable title).
    pub fn bare(mut self) -> TextArea {
        self.bare = true;
        self
    }

    /// The text's size, when it isn't the interface's (a document's).
    pub fn input_text_size(mut self, size: Pixels) -> TextArea {
        self.text_px = Some(size);
        self
    }

    pub fn invalid(mut self, invalid: bool) -> TextArea {
        self.invalid = invalid;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> TextArea {
        self.disabled = disabled;
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> TextArea {
        self.force = state;
        self
    }
}

impl Styled for TextArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let focused = self.force == Some(Interaction::FocusVisible) || self.state.read(cx).focus_handle(cx).is_focused(window);
        let hovered = self.force == Some(Interaction::Hover);
        let shell = |hovered| {
            crate::components::text_field::shell(
                &c,
                crate::components::text_field::Shell { focused, invalid: self.invalid, hovered, filled: false },
            )
        };
        let look = shell(hovered);
        let hover = shell(true);
        let (hover_border, hover_fill) = (hover.border, hover.fill);
        let bare = self.bare;
        let frame = div()
            .when(!bare, |d| {
                d.px(px(8.))
                    .py(px(5.))
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(if self.disabled { look.border.opacity(0.6) } else { look.border })
                    .when(!self.disabled, |d| d.bg(look.fill).shadow(look.shadow.clone()))
            })
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .when(!bare && !focused && !self.disabled, |d| d.hover(move |s| s.border_color(hover_border).bg(hover_fill)))
            .child(
                Textarea::new(&self.state)
                    .appearance(false)
                    .disabled(self.disabled)
                    .w_full()
                    .p_0()
                    .when_some(self.text_px, |t, size| t.text_size(size))
                    .when_some(self.rows, |t, h| t.h(h)),
            );
        gpui_kit::base::StyledExt::refine_style(frame, &self.style)
    }
}
