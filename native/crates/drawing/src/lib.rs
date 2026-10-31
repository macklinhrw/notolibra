//! The Drawing applet without UI (docs/drawings.md). The Electron app's
//! `src/drawings/` modules map one to one: `model.ts` → [`model`], `format.ts` → [`format`].

pub mod format;
pub mod merge;
pub mod model;
pub mod references;
pub mod geometry;
pub mod arrows;
pub mod snapping;
pub mod store;
pub mod editor;
pub mod layout;
pub mod markdown;
pub mod math;
pub mod preview_cache;
pub mod paint;
pub mod render;
pub mod svg;
pub mod preview;
pub mod field;
