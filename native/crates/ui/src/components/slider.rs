//! A slider: a value in a range, dragged or stepped with the arrow keys.
//! The caller owns the value; `on_change` reports it while it moves and
//! `on_commit` once it settles (a release, a key step), for settings that
//! save.
//!
//! ```ignore
//! Slider::new("font-size", self.size).range(12., 24.).step(1.).on_change(..).on_commit(..)
//! ```

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::focus;
use crate::state::Interaction;

type Handler = Rc<dyn Fn(&f32, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    disabled: bool,
    force: Option<Interaction>,
    on_change: Option<Handler>,
    on_commit: Option<Handler>,
    style: StyleRefinement,
}

impl Slider {
    pub fn new(id: impl Into<ElementId>, value: f32) -> Slider {
        Slider {
            id: id.into(),
            value,
            min: 0.,
            max: 1.,
            step: 0.01,
            disabled: false,
            force: None,
            on_change: None,
            on_commit: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn range(mut self, min: f32, max: f32) -> Slider {
        self.min = min;
        self.max = max.max(min);
        self
    }

    pub fn step(mut self, step: f32) -> Slider {
        self.step = step.max(f32::EPSILON);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Slider {
        self.disabled = disabled;
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> Slider {
        self.force = state;
        self
    }

    /// The value as it moves.
    pub fn on_change(mut self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Slider {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// The value once it settles.
    pub fn on_commit(mut self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Slider {
        self.on_commit = Some(Rc::new(handler));
        self
    }
}

/// The value at `x` on a track from `left` to `left + width`, snapped to
/// `step` from `min`.
pub fn value_at(x: f32, left: f32, width: f32, thumb: f32, min: f32, max: f32, step: f32) -> f32 {
    let usable = (width - thumb).max(1.);
    let t = ((x - left - thumb / 2.) / usable).clamp(0., 1.);
    let raw = min + t * (max - min);
    (min + ((raw - min) / step).round() * step).clamp(min, max)
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Whether the slider is being dragged, and its track's last bounds.
#[derive(Default)]
struct Drag {
    dragging: Cell<bool>,
    track: Cell<Bounds<Pixels>>,
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let handle = focus::keyed(&self.id, window, cx);
        let drag = window.use_keyed_state(focus::child_id(&self.id, "drag"), cx, |_, _| Rc::new(Drag::default())).read(cx).clone();
        let ringed = self.force == Some(Interaction::FocusVisible) || focus::visible(&handle, window);
        let (min, max, step, value, disabled) =
            (self.min, self.max, self.step, self.value.clamp(self.min, self.max.max(self.min)), self.disabled);
        let t = if max > min { (value - min) / (max - min) } else { 0. };
        // November 4, 2026: a 4 px track of the text colour (sized to 3:1 on
        // the surface, so the whole range shows) filled with the accent up to
        // a solid white thumb with a dark edge and a dark drop (a handle, not
        // a ring). Hover brightens the fill and grows the thumb by 4 px;
        // pressing (dragging) keeps it grown and sinks the fill and the
        // knob a step; focus is a 2 px ring 2 px off the thumb. Disabled is
        // the rest look at the shared disabled opacity, the fill greyed.
        let dragging_now = drag.dragging.get();
        let pressed = self.force == Some(Interaction::Pressed) || (dragging_now && !disabled);
        let hovered = matches!(self.force, Some(Interaction::Hover)) || pressed;
        let track = crate::components::checkbox::alpha_for(c.foreground, c.surface, 0.32, 3.4);
        // Disabled colours are mixed toward the surface (opaque), so the
        // thumb never shows the fill through it.
        let faded = |color: Hsla| crate::theme::mix(c.surface.opacity(1.), color.opacity(1.), crate::tokens::DISABLED_OPACITY);
        let track = if disabled { faded(track) } else { track };
        let fill = if disabled {
            faded(c.muted_foreground)
        } else if hovered {
            crate::theme::mix(c.accent, c.foreground, 0.2)
        } else {
            c.accent
        };
        // The handle is white in every theme (a lit knob, as macOS draws it).
        let knob = if disabled { faded(gpui_kit::white()) } else { gpui_kit::white() };
        let fill_hover = crate::theme::mix(c.accent, c.foreground, 0.2);
        let group: SharedString = "ui-slider".into();
        let thumb = 16.;
        let (on_change, on_commit) = (self.on_change.clone(), self.on_commit.clone());
        let dragging = drag.dragging.get();
        let paint_drag = drag.clone();
        let canvas_el = canvas(
            {
                let drag = drag.clone();
                move |bounds, _, _| drag.track.set(bounds)
            },
            move |_, _, window, _| {
                // While dragged, the pointer is followed anywhere in the window.
                if paint_drag.dragging.get() {
                    let (moved, released) = (paint_drag.clone(), paint_drag.clone());
                    let (change, commit) = (on_change.clone(), on_commit.clone());
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && moved.dragging.get() {
                            let track = moved.track.get();
                            let next = value_at(
                                f32::from(event.position.x),
                                f32::from(track.left()),
                                f32::from(track.size.width),
                                thumb,
                                min,
                                max,
                                step,
                            );
                            if let Some(change) = &change {
                                change(&next, window, cx);
                            }
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && released.dragging.replace(false) {
                            let track = released.track.get();
                            let next = value_at(
                                f32::from(event.position.x),
                                f32::from(track.left()),
                                f32::from(track.size.width),
                                thumb,
                                min,
                                max,
                                step,
                            );
                            if let Some(commit) = &commit {
                                commit(&next, window, cx);
                            }
                            window.refresh();
                        }
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let (key_change, key_commit) = (self.on_change.clone(), self.on_commit.clone());
        let (press_change, press_drag, press_focus) = (self.on_change.clone(), drag.clone(), handle.clone());
        let slider = div()
            .id(self.id)
            .role(Role::Slider)
            .when(!disabled, |d| d.track_focus(&handle))
            .relative()
            .w(px(160.))
            .h(px(20.))
            .flex_none()
            .when(!disabled, |d| d.cursor_pointer())
            .when(!disabled, |d| d.group(group.clone()))
            .child(canvas_el)
            .child(div().absolute().left_0().right_0().top(px(8.)).h(px(4.)).rounded_full().bg(track))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(8.))
                    .h(px(4.))
                    .w(px(thumb / 2.))
                    .rounded_l_full()
                    .bg(fill)
                    .when(!disabled && !pressed, |d| d.group_hover(group.clone(), move |s| s.bg(fill_hover))),
            )
            .child(
                // The thumb's travel: its centre goes from one half-thumb
                // in from the left to one half-thumb in from the right.
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(thumb / 2.))
                    .right(px(thumb / 2.))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(8.))
                            .h(px(4.))
                            .w(relative(t))
                            .bg(fill)
                            .when(!disabled && !pressed, |d| d.group_hover(group.clone(), move |s| s.bg(fill_hover))),
                    )
                    // Hover and dragging lay a round plate of the text colour
                    // behind the thumb (crisp, no blur), stronger while held.
                    .when(hovered, |d| {
                        let plate = if pressed { thumb + 16. } else { thumb + 12. };
                        d.child(
                            div()
                                .absolute()
                                .left(relative(t))
                                .top(px((20. - plate) / 2.))
                                .ml(px(-plate / 2.))
                                .size(px(plate))
                                .rounded_full()
                                .bg(c.foreground.opacity(if pressed { 0.2 } else { 0.12 })),
                        )
                    })
                    .child({
                        let drawn = if pressed {
                            thumb + 6.
                        } else if hovered {
                            thumb + 4.
                        } else {
                            thumb
                        };
                        let drop = BoxShadow {
                            color: gpui_kit::black().opacity(if pressed {
                                0.6
                            } else if hovered {
                                0.55
                            } else {
                                0.45
                            }),
                            offset: point(px(0.), px(if pressed { 2. } else { 1. })),
                            blur_radius: px(if pressed {
                                4.
                            } else if hovered {
                                3.
                            } else {
                                2.
                            }),
                            spread_radius: px(0.),
                            inset: false,
                        };
                        div()
                            .absolute()
                            .left(relative(t))
                            .top(px((20. - drawn) / 2.))
                            .ml(px(-drawn / 2.))
                            .size(px(drawn))
                            .rounded_full()
                            .bg(knob)
                            .border_1()
                            .border_color(gpui_kit::black().opacity(0.35))
                            .shadow(vec![drop])
                            .when(!disabled && !hovered, |d| {
                                d.group_hover(group.clone(), move |s| {
                                    s.size(px(thumb + 4.)).top(px((20. - thumb - 4.) / 2.)).ml(px(-(thumb + 4.) / 2.))
                                })
                            })
                            .when(ringed, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(-5.))
                                        .left(px(-5.))
                                        .right(px(-5.))
                                        .bottom(px(-5.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(c.ring),
                                )
                            })
                    }),
            )
            .when(!disabled, |d| {
                d.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    // Stopping the press also stops gpui's focus-on-press.
                    press_focus.focus(window, cx);
                    cx.stop_propagation();
                    press_drag.dragging.set(true);
                    let track = press_drag.track.get();
                    let next =
                        value_at(f32::from(event.position.x), f32::from(track.left()), f32::from(track.size.width), thumb, min, max, step);
                    if let Some(change) = &press_change {
                        change(&next, window, cx);
                    }
                    window.refresh();
                })
                .on_key_down(move |event, window, cx| {
                    let next = match event.keystroke.key.as_str() {
                        "right" | "up" => value + step,
                        "left" | "down" => value - step,
                        "home" => min,
                        "end" => max,
                        _ => return,
                    };
                    cx.stop_propagation();
                    let next = (min + ((next - min) / step).round() * step).clamp(min, max);
                    if let Some(change) = &key_change {
                        change(&next, window, cx);
                    }
                    if let Some(commit) = &key_commit {
                        commit(&next, window, cx);
                    }
                })
            });
        let _ = dragging;
        let _ = fill_quad;
        gpui_kit::base::StyledExt::refine_style(slider, &self.style)
    }
}

fn fill_quad(bounds: Bounds<Pixels>, radius: Pixels, color: Hsla) -> PaintQuad {
    quad(bounds, radius, color, px(0.), transparent_black(), Default::default())
}

#[cfg(test)]
mod tests {
    use super::value_at;

    #[test]
    fn values_snap_to_steps_within_the_range() {
        // A 132 px track with a 16 px thumb: 116 px of travel from 8 to 124.
        assert_eq!(value_at(8., 0., 132., 16., 12., 24., 1.), 12.);
        assert_eq!(value_at(124., 0., 132., 16., 12., 24., 1.), 24.);
        assert_eq!(value_at(66., 0., 132., 16., 12., 24., 1.), 18.);
        assert_eq!(value_at(-50., 0., 132., 16., 12., 24., 1.), 12.);
        assert_eq!(value_at(500., 0., 132., 16., 0., 1., 0.25), 1.);
    }
}
