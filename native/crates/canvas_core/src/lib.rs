//! A UI-free foundation for 2D canvases: the Drawing applet now, the Artboard
//! applet next. Nothing here knows about gpui, shapes or files; views supply
//! input and draw what these modules compute.
//!
//! - [`geom`]: points, boxes, rotation, segment and polygon tests.
//! - [`camera`]: page ↔ screen mapping, zooming about a point, fitting.
//! - [`spatial`]: a uniform-grid index of boxes for culling and hit candidates.
//! - [`fractional`]: fractional z-order keys (the `fractional-indexing` algorithm).
//! - [`freehand`]: pressure-sensitive ink outlines (perfect-freehand's algorithm).
//! - [`history`]: records by id with batched undo steps.
//! - [`json`]: JSON exactly as JavaScript reads and writes it.
//! - [`records`]: JSON records flattened for the text CRDT's record merge.
//! - [`text`]: fonts, shaping and measurement shared by every renderer.
//! - [`raster`]: CPU rendering into tiles, previews and PNGs.
//! - [`tiles`]: the tile grid and the background workers that render it.

pub mod camera;
pub mod fractional;
pub mod freehand;
pub mod geom;
pub mod history;
pub mod json;
pub mod raster;
pub mod records;
pub mod spatial;
pub mod text;
pub mod tiles;
