//! A horizontal slider for the inspector's opacity: drags anywhere until the
//! release (the range input's pointer capture), reporting each value and the
//! end of the drag, so one drag is one undo step (`setOpacity(value, commit)`).

use gpui_kit::*;
use std::rc::Rc;

type OnChange = Rc<dyn Fn(f64, bool, &mut Window, &mut App)>;

pub struct OpacitySlider {
    pub value: f64,
    pub track: Hsla,
    pub fill: Hsla,
    pub on_change: OnChange,
}

impl IntoElement for OpacitySlider {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// Whether a drag is in progress, shared by the frame's listeners and the next frame's.
#[derive(Default)]
pub struct SliderState {
    dragging: Rc<std::cell::Cell<bool>>,
}

impl Element for OpacitySlider {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some("artboard-opacity".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(16.).into();
        style.flex_grow = 1.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::BlockMouse)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
        let track = Bounds { origin: point(bounds.origin.x, bounds.center().y - px(2.)), size: size(bounds.size.width, px(4.)) };
        window.paint_quad(quad(track, px(2.), self.track, px(0.), transparent_black(), BorderStyle::Solid));
        let x = bounds.origin.x + bounds.size.width * self.value.clamp(0., 1.) as f32;
        let filled = Bounds { origin: track.origin, size: size(x - track.origin.x, track.size.height) };
        window.paint_quad(quad(filled, px(2.), self.fill, px(0.), transparent_black(), BorderStyle::Solid));
        let knob = Bounds { origin: point(x - px(6.), bounds.center().y - px(6.)), size: size(px(12.), px(12.)) };
        window.paint_quad(quad(knob, px(6.), self.fill, px(0.), transparent_black(), BorderStyle::Solid));
        let value_at = move |position: Point<Pixels>| ((position.x - bounds.origin.x) / bounds.size.width).clamp(0., 1.) as f64;
        let on_change = self.on_change.clone();
        let hitbox = hitbox.clone();
        window.with_element_state::<SliderState, _>(id.expect("slider id"), |state, window| {
            let state = state.unwrap_or_default();
            let dragging = state.dragging.clone();
            {
                let (dragging, on_change, hitbox) = (dragging.clone(), on_change.clone(), hitbox.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                        dragging.set(true);
                        on_change(value_at(event.position), false, window, cx);
                        cx.stop_propagation();
                    }
                });
            }
            {
                let (dragging, on_change) = (dragging.clone(), on_change.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && dragging.get() && event.pressed_button == Some(MouseButton::Left) {
                        on_change(value_at(event.position), false, window, cx);
                    }
                });
            }
            {
                let dragging = dragging.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && dragging.get() && event.button == MouseButton::Left {
                        dragging.set(false);
                        on_change(value_at(event.position), true, window, cx);
                    }
                });
            }
            ((), state)
        });
        let _ = cx;
    }
}
