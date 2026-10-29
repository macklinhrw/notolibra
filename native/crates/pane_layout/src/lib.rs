//! The pane workspace's model, ported from the Electron app's TypeScript
//! (`src/workspace`). Nothing here depends on gpui: the native workspace view
//! (`crates/app/src/workspace`) holds a [`Layout`], plans every change with
//! these functions, and draws the result.
//!
//! | Module | Source |
//! | --- | --- |
//! | [`layout`] | `panes.ts` (descriptors), `layout.ts` (`decodeLayout`), Dockview's serialized grid |
//! | [`geometry`] | `geometry.ts`: split, move, close, swap, step, edge and resize planning |
//! | [`floating`] | native only: floating groups and where they dock again |
//! | [`placement`] | `placement.ts`: the drag hit test and its labels |
//! | [`sizing`] | `sizing.ts`, `sizing-align.ts`: durable sizes, hidden reservations |
//! | [`tab_strip`] | `tab-strip.ts`'s planner |
//! | [`toggle`] | `toggle-targets.ts`: what the pane toggles show and hide |
//! | [`recency`] | `tab-recency.ts` |
//! | [`navigation`] | `navigation.ts`: back and forward per group |
//! | [`workspaces`] | `workspaces.ts`: the list of Zen-style workspaces and its edits |
//!
//! Layouts keep Dockview's serialized shape, so a native layout reads as an
//! Electron one: `{ panels, grid: { root, width, height, orientation },
//! activeGroup }`, sizes in pixels along each branch's axis.

pub mod floating;
pub mod geometry;
pub mod layout;
pub mod navigation;
pub mod placement;
pub mod recency;
pub mod sizing;
pub mod tab_strip;
pub mod toggle;
pub mod workspaces;

pub use geometry::{Bounds, DockPlan, Edge};
pub use layout::{FloatingGroup, GridNode, Group, Layout, MinimizedGroup, NodeData, Orientation, PaneDescriptor};
pub use placement::{Drag, Placement};

/// Every pane keeps at least this much room (`minimumWidth`, `minimumHeight`).
pub const MIN_WIDTH: f64 = 180.;
pub const MIN_HEIGHT: f64 = 140.;
