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
pub use gpui_kit::component::input::{
    Escape as InputEscape, IndentInline as InputTab, InputEvent, InputState, SelectAll as InputSelectAll,
};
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
        TextField {
            source,
            size: Size::Md,
            leading: None,
            trailing: None,
            invalid: false,
            disabled: false,
            cleanable: false,
            bare: false,
            filled: false,
            text_px: None,
            force: None,
            style: StyleRefinement::default(),
        }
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
        let filled = self.filled && !self.bare;
        let look = shell(&c, Shell { focused, invalid: self.invalid, hovered, filled });
        let hover = shell(&c, Shell { focused, invalid: self.invalid, hovered: true, filled });
        let (hover_border, hover_fill) = (hover.border, hover.fill);
        let frame = div()
            .flex()
            .items_center()
            .gap(size.gap())
            .h(size.height())
            .px(if size == Size::Xs { px(5.) } else { size.padding_x() - px(2.) })
            .rounded(size.radius())
            .when(!self.bare, |d| {
                d.border_1()
                    .border_color(if self.disabled { look.border.opacity(0.6) } else { look.border })
                    .when(!self.disabled, |d| d.bg(look.fill).shadow(look.shadow.clone()))
            })
            .font_family(FONT)
            .text_style(size.text())
            .text_color(c.foreground)
            .when(!focused && !self.disabled && !self.bare, |d| d.hover(move |s| s.border_color(hover_border).bg(hover_fill)))
            .children(
                self.leading.map(|leading| div().flex_none().flex().items_center().when(self.disabled, |d| d.opacity(0.5)).child(leading)),
            )
            .child(match self.source {
                Source::State(state) => Input::new(&state)
                    .appearance(false)
                    .cleanable(self.cleanable)
                    .disabled(self.disabled)
                    .flex_1()
                    .min_w_0()
                    .text_size(text_px)
                    .p_0()
                    .into_any_element(),
                Source::View(view) => {
                    view.update(cx, |input, _| input.set_text_size(text_px));
                    view.into_any_element()
                }
            })
            .children(
                self.trailing
                    .map(|trailing| div().flex_none().flex().items_center().when(self.disabled, |d| d.opacity(0.5)).child(trailing)),
            );
        gpui_kit::base::StyledExt::refine_style(frame, &self.style)
    }
}

crate::sizable!(TextField);

/// What an input shell shows: focus, an invalid value, the pointer, and
/// whether it's the filled variant.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Shell {
    pub focused: bool,
    pub invalid: bool,
    pub hovered: bool,
    pub filled: bool,
}

/// An input shell's edge, fill and shadows.
pub(crate) struct ShellLook {
    pub border: Hsla,
    pub fill: Hsla,
    pub shadow: Vec<BoxShadow>,
}

/// The frame every text input shares (text fields, text areas, select
/// triggers, steppers), after T3 Code's input (November 4, 2026,
/// docs/design-system.md → Inputs): a hairline of the text colour on a
/// faint lift of it, so it reads on any surface; a 1 px rim of light
/// inside the top edge and a dark 1 px drop at rest. Focus turns the edge
/// to the ring colour with a soft 3 px wash *inside* it (no outer glow);
/// an invalid value is a quiet danger edge at rest that strengthens on
/// focus. Hover lifts the edge a step.
pub(crate) fn shell(c: &crate::theme::Colors, state: Shell) -> ShellLook {
    let inset = |color: Hsla, y: f32, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: true,
    };
    let drop = BoxShadow {
        color: gpui_kit::black().opacity(0.14),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    };
    let rim = inset(c.foreground.opacity(0.05), 1., 0.);
    let alpha_for = crate::components::checkbox::alpha_for;
    // Pass 2 (November 4, 2026): edges are sized by measured contrast on
    // the surface, so faint themes (Solarized's teal) keep a visible frame:
    // rest at least 1.8:1, hover 2.6:1 with a lifted fill; an invalid edge
    // reads 3:1 at rest. A light ring colour (Gruvbox's yellow) gets a
    // quieter wash, so focus isn't the loudest thing on a form.
    let wash = if crate::tint::relative_luminance(c.ring.opacity(1.)) > 0.35 { 0.12 } else { 0.2 };
    match state {
        Shell { invalid: true, focused, .. } => ShellLook {
            border: if focused {
                crate::components::checkbox::danger_edge(c)
            } else {
                alpha_for(crate::components::checkbox::danger_edge(c), c.surface, if state.hovered { 0.8 } else { 0.66 }, 3.)
            },
            fill: c.foreground.opacity(if state.hovered && !focused { 0.06 } else { 0.03 }),
            shadow: if focused { vec![inset(crate::components::checkbox::danger_edge(c).opacity(0.22), 0., 3.)] } else { vec![drop, rim] },
        },
        Shell { focused: true, filled, .. } => ShellLook {
            border: c.ring,
            fill: c.foreground.opacity(if filled { 0.05 } else { 0.03 }),
            shadow: vec![inset(c.ring.opacity(wash), 0., 3.)],
        },
        Shell { filled: true, hovered, .. } => ShellLook {
            border: gpui_kit::transparent_black(),
            fill: c.foreground.opacity(if hovered { 0.12 } else { 0.07 }),
            shadow: Vec::new(),
        },
        Shell { hovered, .. } => ShellLook {
            border: if hovered { alpha_for(c.foreground, c.surface, 0.32, 2.6) } else { alpha_for(c.foreground, c.surface, 0.18, 1.8) },
            fill: c.foreground.opacity(if hovered { 0.06 } else { 0.03 }),
            shadow: vec![drop, rim],
        },
    }
}
