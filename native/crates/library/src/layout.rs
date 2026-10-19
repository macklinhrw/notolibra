//! The grid's layouts (`src/library/layout.ts`). Every card is laid out once
//! per size or width change; the view draws only the tiles near the scroll
//! position. Justified rows fill the width at about `size` high (the last row
//! isn't stretched); waterfall fills the shortest column; grid uses square
//! cells; list uses fixed rows.
//!
//! Tiles are in the items' order, so a tile's index is its item's index in
//! the list laid out (the TypeScript keeps the id in each tile).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Justified,
    /// "Waterfall".
    Masonry,
    Grid,
    List,
}

impl Layout {
    /// The layout menu's label (`layoutLabels`).
    pub fn label(self) -> &'static str {
        match self {
            Layout::Justified => "Justified",
            Layout::Masonry => "Waterfall",
            Layout::Grid => "Grid",
            Layout::List => "List",
        }
    }
}

/// A card's box in the grid's content coordinates (the label, when shown,
/// sits below `h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridLayout {
    pub tiles: Vec<Tile>,
    pub height: f64,
    /// The label's height under each card (0 in a list or without labels).
    pub label: f64,
}

pub const GAP: f64 = 8.;
pub const LABEL_HEIGHT: f64 = 34.;
pub const LIST_ROW: f64 = 44.;

/// A card's aspect ratio: the item's, between 1:8 and 8:1, else 4:3.
pub fn ratio_of(w: Option<f64>, h: Option<f64>) -> f64 {
    match (w.filter(|w| *w != 0.), h.filter(|h| *h != 0.)) {
        (Some(w), Some(h)) => (w / h).clamp(1. / 8., 8.),
        _ => 4. / 3.,
    }
}

/// `layoutGrid(items, layout, width, size, labels)` over the items' sizes.
pub fn layout_grid(sizes: &[(Option<f64>, Option<f64>)], layout: Layout, width: f64, size: f64, labels: bool) -> GridLayout {
    let mut tiles = Vec::with_capacity(sizes.len());
    let label = if labels && layout != Layout::List { LABEL_HEIGHT } else { 0. };
    let width = width.max(1.);
    match layout {
        Layout::List => {
            for index in 0..sizes.len() {
                tiles.push(Tile { index, x: 0., y: index as f64 * LIST_ROW, w: width, h: LIST_ROW });
            }
            GridLayout { tiles, height: sizes.len() as f64 * LIST_ROW, label: 0. }
        }
        Layout::Grid => {
            let columns = ((width + GAP) / (size + GAP)).floor().max(1.);
            let cell = (width - GAP * (columns - 1.)) / columns;
            for index in 0..sizes.len() {
                let (column, row) = ((index as f64) % columns, (index as f64 / columns).floor());
                tiles.push(Tile { index, x: column * (cell + GAP), y: row * (cell + label + GAP), w: cell, h: cell });
            }
            GridLayout { tiles, height: (sizes.len() as f64 / columns).ceil() * (cell + label + GAP), label }
        }
        Layout::Masonry => {
            let columns = ((width + GAP) / (size + GAP)).floor().max(1.);
            let column = (width - GAP * (columns - 1.)) / columns;
            let mut heights = vec![0f64; columns as usize];
            for (index, (w, h)) in sizes.iter().enumerate() {
                let mut shortest = 0;
                for c in 1..heights.len() {
                    if heights[c] < heights[shortest] - 0.5 {
                        shortest = c;
                    }
                }
                let height = column / ratio_of(*w, *h);
                tiles.push(Tile { index, x: shortest as f64 * (column + GAP), y: heights[shortest], w: column, h: height });
                heights[shortest] += height + label + GAP;
            }
            GridLayout { tiles, height: heights.iter().copied().fold(0., f64::max), label }
        }
        Layout::Justified => {
            let mut row: Vec<usize> = Vec::new();
            let (mut row_width, mut y) = (0., 0.);
            let flush = |row: &mut Vec<usize>, row_width: &mut f64, y: &mut f64, tiles: &mut Vec<Tile>, last: bool| {
                if row.is_empty() {
                    return;
                }
                let gaps = GAP * (row.len() as f64 - 1.);
                let natural = *row_width + gaps;
                let scale = if last && natural < width { 1. } else { (width - gaps) / *row_width };
                let h = size * scale;
                let mut x = 0.;
                for &index in row.iter() {
                    let w = ratio_of(sizes[index].0, sizes[index].1) * h;
                    tiles.push(Tile { index, x, y: *y, w, h });
                    x += w + GAP;
                }
                *y += h + label + GAP;
                row.clear();
                *row_width = 0.;
            };
            for (index, (w, h)) in sizes.iter().enumerate() {
                row.push(index);
                row_width += ratio_of(*w, *h) * size;
                if row_width + GAP * (row.len() as f64 - 1.) >= width {
                    flush(&mut row, &mut row_width, &mut y, &mut tiles, false);
                }
            }
            flush(&mut row, &mut row_width, &mut y, &mut tiles, true);
            GridLayout { tiles, height: y, label }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// `neighbour(layout, from, direction)`: the tile next to `from` by geometry:
/// left and right in order, up and down the nearest by centre. A tile that
/// isn't laid out gives the first.
pub fn neighbour(layout: &GridLayout, from: usize, direction: Direction) -> Option<usize> {
    let Some(at) = layout.tiles.iter().position(|tile| tile.index == from) else { return layout.tiles.first().map(|t| t.index) };
    match direction {
        Direction::Left => return Some(layout.tiles[at.saturating_sub(1)].index),
        Direction::Right => return Some(layout.tiles[(at + 1).min(layout.tiles.len() - 1)].index),
        _ => {}
    }
    let tile = layout.tiles[at];
    let (cx, cy) = (tile.x + tile.w / 2., tile.y + tile.h / 2.);
    let mut best: Option<Tile> = None;
    let mut score = f64::INFINITY;
    for other in &layout.tiles {
        let oy = other.y + other.h / 2.;
        if if direction == Direction::Down { oy <= cy + 1. } else { oy >= cy - 1. } {
            continue;
        }
        let value = (oy - cy).abs() * 4. + (other.x + other.w / 2. - cx).abs();
        if value < score {
            score = value;
            best = Some(*other);
        }
    }
    Some(best.map_or(tile.index, |t| t.index))
}

/// The tiles worth drawing for a scroll position: those within `margin` of
/// the visible band (the TypeScript draws a viewport's height either side).
pub fn shown(layout: &GridLayout, top: f64, height: f64, margin: f64) -> impl Iterator<Item = &Tile> {
    let label = layout.label;
    layout.tiles.iter().filter(move |tile| tile.y + tile.h + label >= top - margin && tile.y <= top + height + margin)
}
