//! States a component can be told to show, whatever the pointer and focus
//! are doing, so the gallery and the checks can show and capture them.

/// A pointer or focus state shown regardless of input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Interaction {
    Hover,
    Pressed,
    /// Focused from the keyboard: the focus ring.
    FocusVisible,
}

impl Interaction {
    pub const ALL: [Interaction; 3] = [Interaction::Hover, Interaction::Pressed, Interaction::FocusVisible];

    pub fn label(self) -> &'static str {
        match self {
            Interaction::Hover => "Hover",
            Interaction::Pressed => "Pressed",
            Interaction::FocusVisible => "Focus",
        }
    }
}
