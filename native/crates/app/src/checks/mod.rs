//! Verification runs that need the whole app (the workspace and every
//! applet): they live in the app crate, while what they check lives in the
//! crates the app is split into (native/README.md → Crates).

#[cfg(target_os = "macos")]
pub mod images;
pub mod note_suggest;
