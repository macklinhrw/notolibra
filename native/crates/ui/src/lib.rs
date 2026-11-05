//! Notolibra's design system (docs/design-system.md).
//!
//! - **Tokens** ([`tokens`], [`theme`]): semantic colours from the vault's
//!   theme, and the type, size, icon, radius, elevation and motion scales.
//!   Spacing is gpui's own Tailwind-style utilities (`p_2`, `gap_1p5`).
//! - **Behaviour** comes from gpui-base (`gpui_kit::base`): focus, keyboard
//!   activation, accessibility roles, dismissal, positioning.
//! - **Components** ([`components`]) style those primitives from the tokens,
//!   with variants and sizes, and take a caller's `Styled` overrides last.
//! - **Gallery** ([`gallery`]): every component in every state, shown by the
//!   app's Design system applet.
//!
//! App code uses these instead of `gpui_kit::component`'s styled controls or
//! hand-built `div`s, and reads colours from [`colors`] instead of copying
//! palette roles.

pub mod components;
pub mod gallery;
mod scope;
mod state;
mod styled;
pub mod theme;
pub mod tint;
pub mod tokens;

pub use components::*;
pub use scope::{Themed, themed};
pub use state::Interaction;
pub use styled::{Reveal, StyledExt, tabular};
pub use theme::{Colors, Theme, colors, mix, set_theme, theme};
pub use tokens::{Elevation, FONT, IconSize, MONO, Sizable, Size, Type, motion, radius};

/// What a module using the design system imports: `use ui::prelude::*;`.
pub mod prelude {
    pub use crate::components::*;
    pub use crate::styled::StyledExt as _;
    pub use crate::tokens::{Elevation, IconSize, Sizable as _, Type, radius};
    pub use crate::{Interaction, colors};
}
