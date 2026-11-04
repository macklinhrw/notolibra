//! A checkbox, with its label and an optional description: gpui-base's
//! `Checkbox` (Space, the checkbox role, mixed state) styled.
//!
//! `round()` and `color(..)` configure it for things that are completed
//! rather than chosen (a task's circle in its priority's colour).
//!
//! ```ignore
//! Checkbox::new("wrap").label("Wrap lines").checked(wrap).on_change(|checked, _, cx| ..)
//! Checkbox::new(id).round().color(priority).box_size(px(18.)).checked(done)
//! ```

use std::rc::Rc;

use gpui_kit::base::{Checkbox as BaseCheckbox, CheckboxState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// How the box looks: its size, shape and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxLook {
    pub size: Pixels,
    pub round: bool,
    /// The checked fill (the accent by default). A coloured box also
    /// tints its unchecked fill and shows a faint check under the pointer.
    pub color: Option<Hsla>,
}

impl Default for BoxLook {
    fn default() -> BoxLook {
        BoxLook { size: px(16.), round: false, color: None }
    }
}

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    state: CheckboxState,
    label: Option<SharedString>,
    description: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    look: BoxLook,
    disabled: bool,
    invalid: bool,
    force: Option<Interaction>,
    on_change: Option<Handler>,
    tooltip: Option<SharedString>,
    style: StyleRefinement,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>) -> Checkbox {
        Checkbox { id: id.into(), state: CheckboxState::Unchecked, label: None, description: None, accessibility_label: None, look: BoxLook::default(), disabled: false, invalid: false, force: None, on_change: None, tooltip: None, style: StyleRefinement::default() }
    }

    /// What checking it does, shown on hover (a box without a label).
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Checkbox {
        self.tooltip = Some(text.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Checkbox {
        self.state = if checked { CheckboxState::Checked } else { CheckboxState::Unchecked };
        self
    }

    /// Some but not all of what it stands for is checked; activating it checks all.
    pub fn indeterminate(mut self, indeterminate: bool) -> Checkbox {
        if indeterminate {
            self.state = CheckboxState::Indeterminate;
        }
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Checkbox {
        self.label = Some(label.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Checkbox {
        self.description = Some(description.into());
        self
    }

    /// The accessible name when the label is elsewhere.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Checkbox {
        self.accessibility_label = Some(label.into());
        self
    }

    /// A circle instead of a rounded square.
    pub fn round(mut self) -> Checkbox {
        self.look.round = true;
        self
    }

    /// The checked colour (and the unchecked box's tint).
    pub fn color(mut self, color: Hsla) -> Checkbox {
        self.look.color = Some(color);
        self
    }

    /// The box's size (16 px by default).
    pub fn box_size(mut self, size: Pixels) -> Checkbox {
        self.look.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Checkbox {
        self.disabled = disabled;
        self
    }

    /// The form needs it checked (or it's wrong): a danger edge.
    pub fn invalid(mut self, invalid: bool) -> Checkbox {
        self.invalid = invalid;
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> Checkbox {
        self.force = state;
        self
    }

    /// The next value when activated.
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Checkbox {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The box alone, for menus and tables that draw a check state.
pub fn indicator(state: CheckboxState, hovered: bool, cx: &App) -> Div {
    indicator_with(state, Mark { hovered, ..Mark::default() }, BoxLook::default(), None, cx)
}

/// What the box shows besides its state.
#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    hovered: bool,
    pressed: bool,
    invalid: bool,
}

/// The box (November 4, 2026, after T3 Code's checkbox): unchecked, a
/// hairline of the text colour on a faint lift of it with a dark 1 px drop;
/// checked, the accent under a stroke-3 tick in the accent's ink. Hover
/// strengthens the edge (or the accent, when checked); pressing deepens
/// the fill; an invalid box has a danger edge.
fn indicator_with(state: CheckboxState, mark: Mark, look: BoxLook, group: Option<SharedString>, cx: &App) -> Div {
    let c = *crate::colors(cx);
    let on = state != CheckboxState::Unchecked;
    let fill = look.color.unwrap_or(c.accent);
    let fill_hover = crate::theme::mix(fill, c.foreground, 0.26);
    let ink = if look.color.is_some() { c.surface_sunken } else { ink_on(fill, &c) };
    let tinted = look.color.is_some();
    let size = f32::from(look.size);
    let check = (size * 0.75).round();
    let shape = if look.round { radius::FULL } else { radius::SM };
    let edge = |strength: f32| if mark.invalid { c.danger.opacity(0.75) } else { c.foreground.opacity(strength) };
    let rest_border = if tinted { fill } else if mark.hovered || mark.pressed { edge(0.7) } else { edge(0.45) };
    let rest_fill = if tinted {
        fill.opacity(if mark.hovered { 0.18 } else { 0.1 })
    } else if mark.pressed {
        c.foreground.opacity(0.16)
    } else if mark.hovered {
        c.foreground.opacity(0.12)
    } else {
        c.foreground.opacity(0.04)
    };
    let on_fill = if mark.hovered || mark.pressed { fill_hover } else { fill };
    let drop = BoxShadow { color: gpui_kit::black().opacity(0.14), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false };
    div()
        .size(look.size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(shape)
        .border(px(if tinted { 1.5 } else { 1. }))
        .border_color(if on { on_fill } else { rest_border })
        .bg(if on { on_fill } else { rest_fill })
        .when(!tinted, |d| d.shadow(vec![drop]))
        .when(state == CheckboxState::Checked, |d| d.child(svg().path("bold-icons/check.svg").size(px(check)).text_color(ink)))
        .when(state == CheckboxState::Indeterminate, |d| d.child(div().w(px((size * 0.5).round())).h(px(2.)).rounded_full().bg(ink)))
        .when_some(group, |d, group| {
            if on {
                return d.group_hover(group.clone(), move |s| s.border_color(fill_hover).bg(fill_hover));
            }
            let hover_border = if tinted { fill } else { edge(0.7) };
            let hover_fill = if tinted { fill.opacity(0.18) } else { c.foreground.opacity(0.12) };
            d.group_hover(group.clone(), move |s| s.border_color(hover_border).bg(hover_fill))
                // A faint check shows what a click will do.
                .when(tinted, |d| d.child(div().invisible().group_hover(group, |s| s.visible()).child(svg().path("bold-icons/check.svg").size(px(check)).text_color(fill))))
        })
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let state = self.state;
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = self.force == Some(Interaction::FocusVisible) || crate::components::focus::visible(&focus, window);
        let mark = Mark { hovered: self.force == Some(Interaction::Hover), pressed: self.force == Some(Interaction::Pressed), invalid: self.invalid };
        let group: SharedString = "ui-checkbox".into();
        let shape = if self.look.round { radius::FULL } else { radius::SM };
        let box_ = indicator_with(state, mark, self.look, (!self.disabled).then(|| group.clone()), cx).when(ringed, |d| d.relative().child(control_ring(shape, if self.invalid { c.danger } else { c.ring })));
        let accessible = self.accessibility_label.clone().or_else(|| self.label.clone());
        let text = self.label.map(|label| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().text_style(Type::Body).font_weight(FontWeight::MEDIUM).text_color(c.foreground).child(label))
                .when_some(self.description, |d, description| d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description)))
        });
        let has_text = text.is_some();
        let on_change = self.on_change;
        let checkbox = BaseCheckbox::new(self.id)
            .group(group)
            .state(state)
            .disabled(self.disabled)
            .track_focus(&focus)
            .when_some(accessible, |d, label| d.accessibility_label(label))
            .flex()
            .items_start()
            .gap(px(8.))
            .font_family(FONT)
            .when(!self.disabled, |d| d.cursor_pointer())
            .when(self.disabled, |d| d.opacity(0.6))
            .child(if has_text { div().flex_none().h(px(19.5)).flex().items_center().child(box_) } else { box_ })
            .children(text)
            .when_some(self.tooltip, |d, tip| d.tooltip(crate::components::tooltip::tip(tip)))
            .when_some(on_change, |d, handler| d.on_change(move |next, _, window, cx| handler(&(next == CheckboxState::Checked), window, cx)));
        gpui_kit::base::StyledExt::refine_style(checkbox, &self.style)
    }
}

/// A control's focus ring: 2 px in `color`, 2 px off the control, so it
/// reads as focus even on an accent fill (a checked box, a chosen swatch)
/// and takes no layout room. Add it as a child; the control is its
/// containing block. (November 4, 2026: `focus::ring` sits 1 px off,
/// which on a checked box read as a bigger box; requests.md B1.)
pub(crate) fn control_ring(radius: Pixels, color: Hsla) -> Div {
    let offset = px(4.);
    div().absolute().top(-offset).left(-offset).right(-offset).bottom(-offset).rounded(radius + offset).border_2().border_color(color)
}

/// The ink for marks drawn on `fill` (a tick, a radio's dot, a chosen
/// day's number): whichever of the theme's accent ink, background and text
/// colour contrasts most with it. Tokyo Night's accent ink is white on a
/// light blue (about 2.5:1); its background gives about 7:1.
pub(crate) fn ink_on(fill: Hsla, c: &crate::theme::Colors) -> Hsla {
    let luminance = |color: Hsla| {
        let rgb = color.to_rgb();
        let channel = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
    };
    let contrast = |a: Hsla, b: Hsla| {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    };
    let preferred = c.accent_foreground;
    if contrast(preferred, fill) >= 4.5 {
        return preferred;
    }
    [c.background, c.foreground].into_iter().fold(preferred, |best, candidate| if contrast(candidate, fill) > contrast(best, fill) { candidate } else { best })
}
