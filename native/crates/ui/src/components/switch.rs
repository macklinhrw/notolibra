//! An on/off switch for settings that apply at once: gpui-base's `Switch`
//! (Space, the switch role) as a track and thumb, with an optional label.
//!
//! ```ignore
//! Switch::new("autosave").label("Save automatically").checked(on).on_change(|on, _, cx| ..)
//! ```

use std::rc::Rc;

use gpui_kit::base::Switch as BaseSwitch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type, radius};

type Handler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    size: Size,
    label: Option<SharedString>,
    trailing: bool,
    description: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    force: Option<Interaction>,
    on_change: Option<Handler>,
    style: StyleRefinement,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>) -> Switch {
        Switch {
            id: id.into(),
            checked: false,
            disabled: false,
            size: Size::Md,
            label: None,
            trailing: false,
            description: None,
            accessibility_label: None,
            force: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn checked(mut self, checked: bool) -> Switch {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Switch {
        self.disabled = disabled;
        self
    }

    /// `Sm` (or smaller) draws the compact 26 × 14 switch; others 30 × 18.

    /// The label first and the switch at the row's end: a settings row
    /// (it stretches in a column; give it `flex_1` beside other items).
    pub fn trailing(mut self) -> Switch {
        self.trailing = true;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Switch {
        self.label = Some(label.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Switch {
        self.description = Some(description.into());
        self
    }

    /// The accessible name of a switch whose label is elsewhere (a
    /// settings row's title).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Switch {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> Switch {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Switch {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let compact = matches!(self.size, Size::Xs | Size::Sm);
        // November 4, 2026, after T3 Code's switch (30 × 18, a 14 px thumb):
        // off, a track of the text colour at 28% under a muted thumb, so the
        // on state (the accent under a white thumb, as the slider's) is the louder one; hover lifts
        // the track a step; pressing stretches the thumb.
        let (width, height, inset) = if compact { (26., 14., 2.) } else { (30., 18., 2.) };
        let thumb = height - inset * 2.;
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = self.force == Some(Interaction::FocusVisible) || crate::components::focus::visible(&focus, window);
        let hovered = matches!(self.force, Some(Interaction::Hover | Interaction::Pressed));
        let pressed = self.force == Some(Interaction::Pressed);
        let group: SharedString = "ui-switch".into();
        // Hover lifts the track toward the text; pressing sinks it toward the
        // window (and stretches the thumb), so the two read apart. The off
        // track keeps a hairline sized to 3:1 on the surface, so its shape
        // shows in faint themes.
        let alpha_for = crate::components::checkbox::alpha_for;
        let track_on = match (hovered, pressed) {
            (_, true) => crate::theme::mix(c.accent, c.background, 0.24),
            (true, false) => crate::theme::mix(c.accent, c.foreground, 0.28),
            _ => c.accent,
        };
        let track_on_hover = crate::theme::mix(c.accent, c.foreground, 0.28);
        let track_off = c.foreground.opacity(if pressed {
            0.14
        } else if hovered {
            0.34
        } else {
            0.22
        });
        let track_off_hover = c.foreground.opacity(0.34);
        let checked = self.checked;
        let stretch: f32 = if pressed { (thumb * 0.2_f32).round() } else { 0. };
        let travel = width - thumb - inset * 2.;
        let edge_color = alpha_for(c.foreground, c.surface, if hovered { 0.5 } else { 0.3 }, if hovered { 4. } else { 3. });
        let edge = BoxShadow { color: edge_color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: true };
        let track = div()
            .flex_none()
            .relative()
            .w(px(width))
            .h(px(height))
            .rounded_full()
            .bg(if checked { track_on } else { track_off })
            .when(!checked, |d| d.shadow(vec![edge]))
            .when(!self.disabled, |d| d.group_hover(group.clone(), move |s| s.bg(if checked { track_on_hover } else { track_off_hover })))
            .when(ringed, |d| d.child(crate::components::focus::inset_ring(radius::FULL, c.ring, c.background)))
            .child(
                div()
                    .absolute()
                    .top(px(inset))
                    .left(px(inset + if checked { travel - stretch } else { 0. }))
                    .h(px(thumb))
                    .w(px(thumb + stretch))
                    .rounded_full()
                    .bg(if checked { gpui_kit::white() } else { crate::theme::mix(c.muted_foreground, c.foreground, 0.25) })
                    // A dark hairline keeps the white thumb's edge on a light accent.
                    .when(checked, |d| d.border_1().border_color(gpui_kit::black().opacity(0.2)))
                    .shadow(vec![BoxShadow {
                        color: gpui_kit::black().opacity(0.3),
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                        inset: false,
                    }]),
            );
        let text = self.label.clone().map(|label| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .when(self.trailing, |d| d.flex_1())
                .child(div().text_style(Type::Body).font_weight(crate::tokens::CONTROL_WEIGHT).text_color(c.foreground).child(label))
                .when_some(self.description, |d, description| {
                    d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description))
                })
        });
        let on_change = self.on_change;
        let accessible = self.accessibility_label.or_else(|| self.label.clone());
        let switch = BaseSwitch::new(self.id)
            .when_some(accessible, |d, label| d.accessibility_label(label))
            .group(group)
            .checked(checked)
            .disabled(self.disabled)
            .track_focus(&focus)
            .flex()
            .items_start()
            .gap(px(8.))
            .when(self.trailing, |d| d.flex_row_reverse().justify_between().min_w_0())
            .font_family(FONT)
            .when(!self.disabled, |d| d.cursor_pointer())
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .child(div().flex_none().h(px(20.)).flex().items_center().child(track))
            .children(text)
            .when_some(on_change, |d, handler| d.on_change(move |next, _, window, cx| handler(&next, window, cx)));
        gpui_kit::base::StyledExt::refine_style(switch, &self.style)
    }
}

crate::sizable!(Switch);
