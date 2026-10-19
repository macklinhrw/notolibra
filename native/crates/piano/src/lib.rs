//! The Piano applet's model and MIDI input, without gpui. See
//! native/README.md, Piano applet, and docs/piano.md.

pub mod model;
pub mod session;

#[cfg(target_os = "macos")]
pub mod midi;
