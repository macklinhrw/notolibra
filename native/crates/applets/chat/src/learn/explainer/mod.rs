//! Explainers drawn natively in Learn (docs/learn-explainer-native.md): the
//! page model (`learn::explainer::doc`) laid out in the app's theme, and
//! figures drawn from the figure engine's frames.
//!
//! - [`engine`]: the figure engine (`core.js` and its modules) in QuickJS, with the app's
//!   text measuring; runs a page's scripts and mounts its figures.
//! - [`page`]: an open explainer's state, and the Learn pane's methods for it
//!   (open, back, links, folded sections).
//! - [`view`]: the page's blocks in the house style; [`figure`]: a figure's
//!   card (controls, parts, readout, caption) and its drawing.
//! - [`palette`]: the format's colours in the app's theme.
//! - [`svg_path`]: SVG path data for a figure's `path` shapes.
//! - [`paint`]: a frame's shapes drawn with gpui; [`sprite`]: the ones gpui can't paint (gradients, hatching,
//!   clips, shadows, pictures), rasterized and kept; [`label`]: a figure's rich labels.
//! - [`flow`]: a paragraph's inlines (styled text, code, math, links), wrapped.
//! - [`live`]: figures acting: events, drags, timers and animation, the readout's fade.
//! - [`components`]: checklists, stopwatches, Copy buttons, copy and download links.
//! - [`store`]: checklist ticks and stopwatches kept across runs (the support folder).
//! - [`terms`]: term links' definitions from the lesson's `Terminology.md`.
//! - [`select`]: selecting and copying the page's text, and dragging past the page's edges.
//! - [`find`]: Find (⌘F) on the page.
//! - [`reading`]: the reading settings, the outline, the progress bar at the foot, and reading progress kept.
//! - [`inline`]: a page as a visual inside a chat's reply (`html_render`): only its blocks, at their own height.
//! - [`agent`]: agents' view of a page (`view_explainer`, `explainer_figure`): drawn by Learn in a window never shown, and pictured.

pub mod agent;
pub mod components;
pub mod diagram;
pub mod engine;
pub mod figure;
pub mod find;
pub mod flow;
pub mod inline;
pub mod label;
pub mod lint;
pub mod live;
pub mod page;
pub mod paint;
pub mod palette;
pub mod reading;
pub mod scene;
pub mod select;
pub mod sprite;
pub mod store;
pub mod svg_path;
pub mod terms;
pub mod view;

pub use page::ExplainerPage;
