//! A group of radio buttons: one choice of a few, all visible. gpui-base's
//! `Radio`s (the radio role, position in set) with roving focus: Tab stops
//! on the chosen radio, arrow keys move and choose.
//!
//! ```ignore
//! RadioGroup::new("density").options(["Compact", "Comfortable"]).selected(1).on_change(|i, _, cx| ..)
//! ```

use std::rc::Rc;

use gpui_kit::base::Radio as BaseRadio;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::focus;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// One choice: its label, an optional description, whether it's offered.
#[derive(Clone, Debug)]
pub struct Choice {
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub disabled: bool,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>) -> Choice {
        Choice { label: label.into(), description: None, disabled: false }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Choice {
        self.description = Some(description.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Choice {
        self.disabled = disabled;
        self
    }
}

impl<T: Into<SharedString>> From<T> for Choice {
    fn from(label: T) -> Choice {
        Choice::new(label)
    }
}

#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    choices: Vec<Choice>,
    selected: Option<usize>,
    axis: Axis,
    disabled: bool,
    force: Option<(usize, Interaction)>,
    on_change: Option<Handler>,
    style: StyleRefinement,
}

impl RadioGroup {
    pub fn new(id: impl Into<ElementId>) -> RadioGroup {
        RadioGroup {
            id: id.into(),
            choices: Vec::new(),
            selected: None,
            axis: Axis::Vertical,
            disabled: false,
            force: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn options<C: Into<Choice>>(mut self, choices: impl IntoIterator<Item = C>) -> RadioGroup {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }

    pub fn selected(mut self, index: Option<usize>) -> RadioGroup {
        self.selected = index;
        self
    }

    pub fn horizontal(mut self) -> RadioGroup {
        self.axis = Axis::Horizontal;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> RadioGroup {
        self.disabled = disabled;
        self
    }

    /// Shows the choice `index` in `state` (the gallery, checks).
    pub fn force_state(mut self, state: Option<(usize, Interaction)>) -> RadioGroup {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> RadioGroup {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for RadioGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The 16 px dot, for anything that draws a radio state.
pub fn indicator(checked: bool, hovered: bool, cx: &App) -> Div {
    dot(checked, hovered, false, cx)
}

/// The dot (November 4, 2026, after T3 Code's radio): the checkbox's
/// hairline-on-a-lift at rest, the accent with a 6 px dot of its ink when
/// chosen; hover strengthens the edge or the accent, pressing deepens it.
fn dot(checked: bool, hovered: bool, pressed: bool, cx: &App) -> Div {
    let c = crate::colors(cx);
    // As the checkbox: hover lifts the accent, pressing sinks it; edges
    // are sized by measured contrast on the surface.
    let accent = if pressed {
        crate::theme::mix(c.accent, c.background, 0.24)
    } else if hovered {
        crate::theme::mix(c.accent, c.foreground, 0.26)
    } else {
        c.accent
    };
    let edge = |base, min| crate::components::checkbox::alpha_for(c.foreground, c.surface, base, min);
    let drop = BoxShadow {
        color: gpui_kit::black().opacity(0.14),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    };
    div()
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .shadow(vec![drop])
        .when(checked, |d| {
            d.border_color(accent).bg(accent).child(div().size(px(6.)).rounded_full().bg(crate::components::checkbox::ink_on(c.accent, c)))
        })
        .when(!checked, |d| {
            d.border_color(if hovered || pressed { edge(0.7, 4.5) } else { edge(0.45, 3.) }).bg(c.foreground.opacity(if pressed {
                0.2
            } else if hovered {
                0.1
            } else {
                0.04
            }))
        })
}

impl RenderOnce for RadioGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let count = self.choices.len();
        let enabled: Vec<bool> = self.choices.iter().map(|choice| !choice.disabled && !self.disabled).collect();
        let handles: Vec<FocusHandle> = (0..count)
            .map(|i| focus::keyed(&ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("radio-{i}").into()), window, cx))
            .collect();
        // Tab stops on the chosen radio, or the first offered one.
        let stop = self.selected.filter(|i| enabled.get(*i) == Some(&true)).or_else(|| enabled.iter().position(|e| *e));
        let axis = self.axis;
        let described = self.choices.iter().any(|choice| choice.description.is_some());
        let on_change = self.on_change.clone();
        let keys_handles = handles.clone();
        let keys_enabled = enabled.clone();
        let mut group = gpui_kit::base::RadioGroup::new(self.id.clone())
            .axis(axis)
            .flex()
            .when(axis == Axis::Vertical, |d| d.flex_col().gap(px(if described { 10. } else { 6. })))
            .when(axis == Axis::Horizontal, |d| d.flex_row().flex_wrap().gap(px(16.)))
            .font_family(FONT)
            .on_key_down(move |event, window, cx| {
                let Some(current) = keys_handles.iter().position(|h| h.is_focused(window)) else { return };
                if let Some(next) = crate::components::roving::next(current, &keys_enabled, &event.keystroke.key, axis) {
                    keys_handles[next].focus(window, cx);
                    if let Some(handler) = &on_change {
                        handler(&next, window, cx);
                    }
                    cx.stop_propagation();
                }
            });
        for (index, choice) in self.choices.into_iter().enumerate() {
            let checked = self.selected == Some(index);
            let forced = self.force.filter(|(i, _)| *i == index).map(|(_, state)| state);
            let ringed = forced == Some(Interaction::FocusVisible) || focus::visible(&handles[index], window);
            let hovered = forced == Some(Interaction::Hover);
            let pressed = forced == Some(Interaction::Pressed);
            let group_name: SharedString = format!("ui-radio-{index}").into();
            let (hover_edge, hover_fill) = if checked {
                (crate::theme::mix(c.accent, c.foreground, 0.26), crate::theme::mix(c.accent, c.foreground, 0.26))
            } else {
                (crate::components::checkbox::alpha_for(c.foreground, c.surface, 0.7, 4.5), c.foreground.opacity(0.1))
            };
            let dot = dot(checked, hovered, pressed, cx)
                .when(enabled[index], |d| d.group_hover(group_name.clone(), move |s| s.border_color(hover_edge).bg(hover_fill)))
                .when(ringed, |d| d.relative().child(crate::components::focus::ring(radius::FULL, c.ring)));
            let handler = self.on_change.clone();
            let radio = BaseRadio::new(ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("radio-{index}").into()))
                .group(group_name)
                .checked(checked)
                .disabled(!enabled[index])
                .track_focus(&handles[index])
                .tab_stop(stop == Some(index))
                .set_position(index + 1, count)
                .accessibility_label(choice.label.clone())
                .flex()
                .items_start()
                .gap(px(8.))
                .when(enabled[index], |d| d.cursor_pointer())
                .when(!enabled[index], |d| d.opacity(crate::tokens::DISABLED_OPACITY))
                .child(div().flex_none().h(px(20.)).flex().items_center().child(dot))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_style(Type::Body)
                                .font_weight(crate::tokens::CONTROL_WEIGHT)
                                .text_color(c.foreground)
                                .child(choice.label),
                        )
                        .when_some(choice.description, |d, description| {
                            d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description))
                        }),
                )
                .when_some(handler, |d, handler| d.on_change(move |_, _, window, cx| handler(&index, window, cx)));
            group = group.child(radio);
        }
        gpui_kit::base::StyledExt::refine_style(group, &self.style)
    }
}
