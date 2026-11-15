//! The LilyPond subset the app reads and writes (docs/sheet-music.md).

pub mod ast;
pub mod parse;
pub mod resolve;

pub use parse::{DOCS, Error};
