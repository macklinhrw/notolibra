//! A live status that breathes (T3 Code's `status-pulse`, upstream
//! 67eebaca2): its child's opacity steps between full and half over 2 s,
//! in four steps, so it asks for a frame only four times a second (a
//! frame each vsync made a streaming chat's draws p95 5 ms instead of 1.7,
//! November 4, 2026). Still with reduced motion.
//!
//! ```ignore
//! Pulse::new("working", Icon::new("circle-dot-dashed"))
//! ```

use std::time::Duration;

use gpui_kit::*;

/// One breath.
pub const PERIOD: Duration = Duration::from_millis(2000);

#[derive(IntoElement)]
pub struct Pulse {
    id: ElementId,
    child: AnyElement,
}

impl Pulse {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Pulse {
        Pulse { id: id.into(), child: child.into_any_element() }
    }

    /// The opacity `delta` (0–1) of the way through a breath: down to half
    /// and back, in quarter steps.
    pub fn opacity(delta: f32) -> f32 {
        let step = (delta * 4.).floor() as u32 % 4;
        [1., 0.75, 0.5, 0.75][step as usize]
    }
}

impl RenderOnce for Pulse {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .child(self.child)
            .with_animation(self.id, Animation::new(PERIOD).repeat().with_max_fps(4.), |d, delta| d.opacity(Pulse::opacity(delta)))
    }
}

#[cfg(test)]
mod tests {
    use super::Pulse;

    #[test]
    fn a_breath_steps() {
        assert_eq!(Pulse::opacity(0.), 1.);
        assert_eq!(Pulse::opacity(0.6), 0.5);
        assert_eq!(Pulse::opacity(0.99), 0.75);
    }
}
