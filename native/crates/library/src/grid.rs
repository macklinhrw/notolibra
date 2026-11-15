//! The grid's behaviour beyond layout (`Grid` and the keyboard handler in
//! `LibraryView.tsx`): rubber-band selection, keeping a card in view, edge
//! scrolling, and what each key does.

use crate::layout::{Direction, GridLayout, Layout};
use crate::query::Scope;

/// The canvas's inset inside the grid (`point`'s 12 px).
pub const INSET: f64 = 12.;
/// Rubber bands scroll the grid by this much when the pointer is within
/// [`EDGE`] of its top or bottom.
pub const EDGE_STEP: f64 = 16.;
pub const EDGE: f64 = 30.;

/// Tiles a rubber band from (x0, y0) to (x1, y1) touches, in content
/// coordinates (cards with their labels).
pub fn band_hits(layout: &GridLayout, a: (f64, f64), b: (f64, f64)) -> Vec<usize> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    layout.tiles.iter().filter(|t| t.x < x1 && t.x + t.w > x0 && t.y < y1 && t.y + t.h + layout.label > y0).map(|t| t.index).collect()
}

/// The band's selection: what it started with (⇧ or ⌘) and what it touches.
pub fn band_selection(base: &[String], hits: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in base.iter().cloned().chain(hits) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The edge auto-scroll for a band's pointer at `y` in a grid from `top` to
/// `bottom` (window coordinates).
pub fn edge_scroll(y: f64, top: f64, bottom: f64) -> f64 {
    if y > bottom - EDGE {
        EDGE_STEP
    } else if y < top + EDGE {
        -EDGE_STEP
    } else {
        0.
    }
}

/// `scrollIntoView`: the scroll offset that shows the card (with 8 px to
/// spare), or `None` when it already shows.
pub fn scroll_into_view(layout: &GridLayout, index: usize, scroll_top: f64, client_height: f64) -> Option<f64> {
    let tile = layout.tiles.iter().find(|tile| tile.index == index)?;
    let (top, bottom) = (tile.y, tile.y + tile.h + layout.label);
    if top < scroll_top {
        Some(top - 8.)
    } else if bottom > scroll_top + client_height {
        Some(bottom - client_height + 8.)
    } else {
        None
    }
}

/// A key as the grid hears it: DOM's `key` and `code` with the modifiers
/// (`mod` is ⌘ on macOS).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub key: String,
    pub code: String,
    pub r#mod: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What a key in the grid does.
#[derive(Clone, Debug, PartialEq)]
pub enum GridCommand {
    /// Arrow keys: move by geometry; ⇧ extends.
    Move {
        direction: Direction,
        extend: bool,
    },
    SelectAll,
    Undo,
    Redo,
    FocusSearch,
    ToggleFilters,
    Layout(Layout),
    Scope(Scope),
    OpenViewer,
    /// ⌫: to the trash, or in the trash, delete permanently after asking.
    Trash,
    Rate(u8),
    ClearSelection,
    /// T: the inspector's tag field.
    FocusTags,
    /// R in the Random view: a new order.
    Reshuffle,
    /// Tab: hide or show the sidebar and inspector together.
    TogglePanels,
}

/// The grid's keyboard handler: the command for a key, if it has one.
/// `selected` is whether anything is selected.
pub fn grid_key(key: &Key, scope: &Scope, selected: bool, readonly: bool) -> Option<GridCommand> {
    let direction = match key.key.as_str() {
        "ArrowLeft" => Some(Direction::Left),
        "ArrowRight" => Some(Direction::Right),
        "ArrowUp" => Some(Direction::Up),
        "ArrowDown" => Some(Direction::Down),
        _ => None,
    };
    if let Some(direction) = direction
        && !key.r#mod
    {
        return Some(GridCommand::Move { direction, extend: key.shift });
    }
    let lower = key.key.to_lowercase();
    if key.r#mod && lower == "a" {
        return Some(GridCommand::SelectAll);
    }
    if key.r#mod && lower == "z" {
        return Some(if key.shift { GridCommand::Redo } else { GridCommand::Undo });
    }
    if key.r#mod && lower == "f" {
        return Some(if key.shift { GridCommand::ToggleFilters } else { GridCommand::FocusSearch });
    }
    let digit = key.code.strip_prefix("Digit").and_then(|d| d.parse::<usize>().ok());
    if key.alt
        && let Some(n @ 1..=4) = digit
    {
        // ⌥1–⌥4, in the Electron app's order.
        return Some(GridCommand::Layout([Layout::Grid, Layout::Justified, Layout::Masonry, Layout::List][n - 1]));
    }
    if key.r#mod
        && let Some(n @ 1..=6) = digit
    {
        return Some(GridCommand::Scope(
            [Scope::All, Scope::Uncategorized, Scope::Untagged, Scope::Recent, Scope::Random, Scope::Trash][n - 1].clone(),
        ));
    }
    if key.r#mod {
        return None;
    }
    match key.key.as_str() {
        "Enter" | " " => return Some(GridCommand::OpenViewer),
        "Backspace" | "Delete" => return Some(GridCommand::Trash),
        "Escape" => return selected.then_some(GridCommand::ClearSelection),
        "Tab" => return Some(GridCommand::TogglePanels),
        _ => {}
    }
    if key.key.len() == 1
        && let Some(rating @ 0..=5) = key.key.chars().next().and_then(|c| c.to_digit(10))
        && selected
        && !readonly
    {
        return Some(GridCommand::Rate(rating as u8));
    }
    if lower == "t" && selected {
        return Some(GridCommand::FocusTags);
    }
    if lower == "r" && *scope == Scope::Random {
        return Some(GridCommand::Reshuffle);
    }
    None
}

/// The thumbnail tier for a card's pixel size (`tier`): 128, 256, 512 or 1024.
pub fn thumbnail_tier(pixels: f64) -> u32 {
    [128, 256, 512, 1024].into_iter().find(|size| f64::from(*size) >= pixels).unwrap_or(1024)
}

/// A file size as the inspector shows it (`bytes`).
pub fn format_bytes(size: f64) -> String {
    let k = 1024f64;
    if size < k {
        format!("{size} B")
    } else if size < k * k {
        format!("{:.1} KB", size / k)
    } else if size < k * k * k {
        format!("{:.1} MB", size / (k * k))
    } else {
        format!("{:.2} GB", size / (k * k * k))
    }
}

/// A duration as `m:ss` (`duration`).
pub fn format_duration(seconds: f64) -> String {
    format!("{}:{:02}", (seconds / 60.).floor(), crate::js::round(seconds % 60.))
}
