//! A one-line text field: the text engine is gpui-base's `InputState` (the
//! caller's entity, so it keeps its value, selection and history), drawn by
//! gpui-component's `Input` without its own appearance, inside our frame.
//!
//! ```ignore
//! let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
//! TextField::new(&query).leading_icon("search").size(Size::Sm)
//! ```

use gpui_kit::component::input::Input;
/// The field's state and events, for features that own a [`TextField`]:
/// its text, focus, Enter and Escape.
pub use gpui_kit::component::input::{Escape as InputEscape, InputEvent, InputState, SelectAll as InputSelectAll};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size};

/// What a field edits: an input state drawn inline, or a [`TextInput`]
/// view (its own redraws).
enum Source {
    State(Entity<InputState>),
    View(Entity<crate::components::text_input::TextInput>),
}

#[derive(IntoElement)]
pub struct TextField {
    source: Source,
    size: Size,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    invalid: bool,
    disabled: bool,
    cleanable: bool,
    bare: bool,
    filled: bool,
    text_px: Option<Pixels>,
    force: Option<Interaction>,
    style: StyleRefinement,
}

impl TextField {
    pub fn new(state: &Entity<InputState>) -> TextField {
        TextField::from_source(Source::State(state.clone()))
    }

    /// A field around a [`TextInput`] view, for fields inside large views.
    pub fn input(input: &Entity<crate::components::text_input::TextInput>) -> TextField {
        TextField::from_source(Source::View(input.clone()))
    }

    fn from_source(source: Source) -> TextField {
        TextField { source, size: Size::Md, leading: None, trailing: None, invalid: false, disabled: false, cleanable: false, bare: false, filled: false, text_px: None, force: None, style: StyleRefinement::default() }
    }


    /// The Lucide icon `name` before the text.
    pub fn leading_icon(mut self, name: &str) -> TextField {
        self.leading = Some(Icon::new(name).size(self.size.icon()).into_any_element());
        self
    }

    /// Anything before the text (a prefix, a status dot).
    pub fn leading(mut self, element: impl IntoElement) -> TextField {
        self.leading = Some(element.into_any_element());
        self
    }

    /// Anything after the text (a unit, a button, a shortcut).
    pub fn trailing(mut self, element: impl IntoElement) -> TextField {
        self.trailing = Some(element.into_any_element());
        self
    }

    /// The value is wrong: a danger border and ring.
    pub fn invalid(mut self, invalid: bool) -> TextField {
        self.invalid = invalid;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> TextField {
        self.disabled = disabled;
        self
    }

    /// A clear button while there's text.
    pub fn cleanable(mut self) -> TextField {
        self.cleanable = true;
        self
    }

    /// No frame: the text and its icons on whatever is behind (a palette's
    /// search line, an inline rename).
    pub fn bare(mut self) -> TextField {
        self.bare = true;
        self
    }

    /// A soft fill and no outline until focused (a browser's address bar,
    /// a field that sits in a toolbar among quiet buttons).
    pub fn filled(mut self) -> TextField {
        self.filled = true;
        self
    }

    /// The text's size, when it isn't the size's (a palette's large query).
    pub fn input_text_size(mut self, size: Pixels) -> TextField {
        self.text_px = Some(size);
        self
    }

    /// `FocusVisible` draws the focused frame (the gallery, checks).
    pub fn force_state(mut self, state: Option<Interaction>) -> TextField {
        self.force = state;
        self
    }
}

impl Styled for TextField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let size = self.size;
        let text_px = self.text_px.unwrap_or(size.text().size());
        let state = match &self.source {
            Source::State(state) => state.clone(),
            Source::View(view) => view.read(cx).state.clone(),
        };
        let focused = self.force == Some(Interaction::FocusVisible) || state.read(cx).focus_handle(cx).is_focused(window);
        let hovered = self.force == Some(Interaction::Hover);
        let (border, glow) = match (self.invalid, focused) {
            (true, _) => (c.danger, Some(c.danger.opacity(0.35))),
            (false, true) => (c.accent, Some(c.ring.opacity(0.35))),
            (false, false) => (if hovered { c.muted_foreground.opacity(0.6) } else { c.input }, None),
        };
        let hover_border = c.muted_foreground.opacity(0.6);
        // Filled: the fill carries the field at rest; the frame appears on focus.
        let fill_rest = c.foreground.opacity(0.07);
        let fill_hover = c.foreground.opacity(0.1);
        let filled = self.filled && !self.bare;
        let (border, fill, hover_border, hover_fill) = match (filled, focused || self.invalid) {
            (true, false) => (gpui_kit::transparent_black(), if hovered { fill_hover } else { fill_rest }, gpui_kit::transparent_black(), fill_hover),
            _ => (border, c.background, hover_border, c.background),
        };
        let frame = div()
            .flex()
            .items_center()
            .gap(size.gap())
            .h(size.height())
            .px(size.padding_x() - px(2.))
            .rounded(size.radius())
            .when(!self.bare, |d| d.border_1().border_color(border).bg(fill))
            .font_family(FONT)
            .text_style(size.text())
            .text_color(c.foreground)
            .when(!focused && !self.invalid && !self.disabled && !self.bare, |d| d.hover(move |s| s.border_color(hover_border).bg(hover_fill)))
            .when_some(glow.filter(|_| !self.bare), |d, glow| d.shadow(vec![BoxShadow { color: glow, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false }]))
            .when(self.disabled, |d| d.opacity(0.5))
            .children(self.leading)
            .child(match self.source {
                Source::State(state) => Input::new(&state).appearance(false).cleanable(self.cleanable).disabled(self.disabled).flex_1().min_w_0().text_size(text_px).p_0().into_any_element(),
                Source::View(view) => {
                    view.update(cx, |input, _| input.set_text_size(text_px));
                    view.into_any_element()
                }
            })
            .children(self.trailing);
        gpui_kit::base::StyledExt::refine_style(frame, &self.style)
    }
}

crate::sizable!(TextField);
