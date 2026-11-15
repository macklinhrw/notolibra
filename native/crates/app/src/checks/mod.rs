//! Verification runs that need the whole app (the workspace and every
//! applet): they live in the app crate, while what they check lives in the
//! crates the app is split into (native/README.md → Crates).

pub mod artboard;
pub mod browsing;
pub mod chat;
pub mod code;
pub mod drawing;
pub mod epub;
pub mod explorer;
pub mod feeds;
pub mod graph;
#[cfg(target_os = "macos")]
pub mod images;
pub mod learn;
pub mod library;
pub mod note_suggest;
pub mod organize;
pub mod pdf;
pub mod piano;
pub mod score;
pub mod terminal;
pub mod tools;
