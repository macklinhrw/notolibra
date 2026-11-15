//! Verification runs that need the whole app (the workspace and every
//! applet): they live in the app crate, while what they check lives in the
//! crates the app is split into (native/README.md → Crates).

#[cfg(target_os = "macos")]
pub mod images;
pub mod note_suggest;
pub mod piano;
pub mod score;
pub mod graph;
pub mod feeds;
pub mod terminal;
pub mod explorer;
pub mod artboard;
pub mod library;
pub mod drawing;
pub mod epub;
pub mod pdf;
pub mod code;
pub mod organize;
pub mod chat;
pub mod learn;
pub mod browsing;
pub mod tools;
