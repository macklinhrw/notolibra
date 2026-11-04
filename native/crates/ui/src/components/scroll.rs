//! Scroll areas with the theme's thin scrollbar: draggable, shown while
//! scrolling or hovered, its thumb in the scrollbar colour.
//!
//! ```ignore
//! div().id("results").size_full().overflow_y_scrollbar()   // instead of overflow_y_scroll()
//! // On a frame around the scrolling element, never on it (its track would scroll away):
//! div().relative().child(div().id("list").size_full().overflow_y_scroll().track_scroll(&handle)).vertical_scrollbar(&handle)
//! ```

pub use gpui_kit::component::scroll::ScrollableElement;
