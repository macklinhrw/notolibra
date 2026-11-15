//! The Drawing applet without UI (docs/drawings.md). The Electron app's
//! `src/drawings/` modules map one to one: `model.ts` → [`model`], `format.ts` → [`format`].

pub mod arrows;
pub mod editor;
pub mod field;
pub mod format;
pub mod geometry;
pub mod layout;
pub mod markdown;
pub mod math;
pub mod merge;
pub mod model;
pub mod paint;
pub mod preview;
pub mod preview_cache;
pub mod references;
pub mod render;
pub mod snapping;
pub mod store;
pub mod svg;
