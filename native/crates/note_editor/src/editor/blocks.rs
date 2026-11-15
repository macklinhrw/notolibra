//! Block widgets that replace whole lines in live preview: GFM tables
//! (src/editor/table-preview.tsx, TableEditor) and Obsidian callouts
//! (src/editor/callout-preview.tsx, Callout.tsx). A block sits on its first
//! line, the rest of its lines are hidden, and its range is atomic for the
//! caret. Clicking a callout reveals its source, as in the Electron editor;
//! clicking a table cell reveals the table's Markdown with the caret at that
//! cell (the Electron editor edits cells in place; that comes later).
//!
//! A table wider than the note even with each column at a readable floor
//! scrolls sideways in place (`TableScroll`), as `.lp-table`'s
//! `overflow-x: auto` would, instead of breaking words.
//!
//! Geometry follows the CSS: `.lp-table` (12px above, 18px below, `.note-table`
//! cells 8px 12px with 1px borders, at least 44px tall and 100px wide, the
//! header semibold on the code background, text at .95em) and `.callout`
//! (1em margins, 12px 16px padding, a 10% tint of the type's colour, an 18px
//! icon, the title semibold in that colour, the body 12px below).

use super::layout::{self, LineDecorations, LineLayout, Metrics};
use super::theme::Theme;
use gpui::{Bounds, Hsla, Pixels, Point, Rgba, Window, point, px, size};
use gpui_kit::gpui;
use note_model::table::TableAlignment;
use std::rc::Rc;

/// What a block shows, built from the document each time decorations are.
#[derive(Clone, Debug)]
pub struct BlockSpec {
    pub from: u32,
    pub to: u32,
    pub kind: BlockKind,
    /// A hash of everything that affects the block's layout.
    pub key: u64,
    /// `key` before the embeds in its cells were given content (they join
    /// it, from this, in `MediaCache::apply_lines`).
    pub base_key: u64,
}

impl BlockSpec {
    pub fn new(from: u32, to: u32, key: u64, kind: BlockKind) -> BlockSpec {
        BlockSpec { from, to, kind, key, base_key: key }
    }

    /// Moves the block's document positions by `delta` (text before it
    /// changed length).
    pub fn shift(&mut self, delta: i64) {
        let moved = |pos: u32| (pos as i64 + delta) as u32;
        self.from = moved(self.from);
        self.to = moved(self.to);
        match &mut self.kind {
            BlockKind::Table(table) => {
                for row in &mut table.cell_sources {
                    for source in row {
                        *source = moved(*source);
                    }
                }
            }
            BlockKind::Callout(callout) => {
                callout.title_from = moved(callout.title_from);
                for (_, _, source) in &mut callout.body {
                    *source = moved(*source);
                }
            }
            BlockKind::Math { caret, .. } | BlockKind::Diagram { caret, .. } | BlockKind::Live { caret, .. } => *caret = moved(*caret),
        }
    }
}

#[derive(Clone, Debug)]
pub enum BlockKind {
    Table(TableSpec),
    Callout(CalloutSpec),
    /// A `$$` block (`MathWidget` with `block: true`): the formula, the
    /// surrounding text size, and where a click puts the caret (after the
    /// opening delimiter).
    Math {
        layout: std::sync::Arc<super::math::MathLayout>,
        text_size: Pixels,
        caret: u32,
    },
    /// A fenced `mermaid` block's diagram (`super::diagram`): the image, its
    /// size in points, and where a click puts the caret (the definition's
    /// first line).
    Diagram {
        image: std::sync::Arc<gpui::RenderImage>,
        natural: (f32, f32),
        caret: u32,
    },
    /// A view the note editor lays out and paints in the block's room (a
    /// recording's piano roll, `score_editor::roll`): which, its block's
    /// text, its height, and where its text starts (`</>` puts the caret
    /// there).
    Live {
        key: u64,
        source: std::rc::Rc<str>,
        height: f32,
        caret: u32,
    },
}

/// The cell being edited in place: its text and selection.
#[derive(Clone, Debug)]
pub struct ActiveCell {
    pub row: usize,
    pub column: usize,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct TableSpec {
    pub active: Option<ActiveCell>,
    /// Rows of cells: the cell's display text and its live-preview
    /// decorations; row 0 is the header.
    pub rows: Vec<Vec<(String, LineDecorations)>>,
    pub align: Vec<TableAlignment>,
    /// Each cell's source position, for clicks (`cell_source_position`).
    pub cell_sources: Vec<Vec<u32>>,
    /// Read-only (a chat reply): no table tools under the grid.
    pub read_only: bool,
}

#[derive(Clone, Debug)]
pub struct CalloutSpec {
    /// `--callout-rgb`.
    pub rgb: (u8, u8, u8),
    /// The Lucide icon (`icons/<name>.svg`).
    pub icon: &'static str,
    pub title: String,
    /// The title's inline Markdown (bold, links), as `callouts.ts` keeps the
    /// title's phrasing content; drawn bold in the callout's colour.
    pub title_decorations: LineDecorations,
    /// Where a click on the title row puts the caret: the callout's first
    /// line after its `>` (`edit` in `callout-preview.tsx`).
    pub title_from: u32,
    /// Foldable callouts show a chevron; `-` starts collapsed.
    pub foldable: bool,
    pub collapsed: bool,
    /// Body lines without quote markers, with their decorations and source
    /// line starts (for clicks).
    pub body: Vec<(String, LineDecorations, u32)>,
}

/// What a click on part of a block does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Reveal the source with the caret here (callouts).
    Source(u32),
    /// Edit this table cell in place.
    Cell {
        row: usize,
        column: usize,
    },
    /// The table tools (`.table-tools`).
    AddRow,
    AddColumn,
    TableSource,
}

/// The active cell's geometry (block-relative), for its caret.
#[derive(Clone, Debug)]
pub struct EditingCell {
    pub cell: Bounds<Pixels>,
    pub text_origin: Point<Pixels>,
    pub layout: Rc<LineLayout>,
}

/// Something to paint, relative to the block's top-left.
#[derive(Clone, Debug)]
pub enum Item {
    Rect {
        bounds: Bounds<Pixels>,
        color: Hsla,
        radius: Pixels,
    },
    /// The active cell's outline (`outline: 2px solid; outline-offset: -2px`).
    Outline {
        bounds: Bounds<Pixels>,
        color: Hsla,
    },
    Line {
        origin: Point<Pixels>,
        layout: Rc<LineLayout>,
    },
    Icon {
        bounds: Bounds<Pixels>,
        path: &'static str,
        color: Hsla,
    },
    /// A raster image (a diagram) filling `bounds`.
    Image {
        bounds: Bounds<Pixels>,
        image: std::sync::Arc<gpui::RenderImage>,
    },
    /// A formula, painted with its baseline-left at `origin`.
    Math {
        origin: Point<Pixels>,
        layout: std::sync::Arc<super::math::MathLayout>,
    },
}

#[derive(Clone, Debug)]
pub struct BlockLayout {
    pub height: Pixels,
    pub items: Vec<Item>,
    /// Click targets (block-relative).
    pub targets: Vec<(Bounds<Pixels>, Target)>,
    pub editing: Option<EditingCell>,
    /// Rendered links in table cells (block-relative) and their targets: a
    /// click follows them rather than editing the cell, as `TableEditor`'s
    /// mousedown leaves `a` alone.
    pub links: Vec<(Bounds<Pixels>, String)>,
    /// Table cells' drawn text (block-relative), so a press or drag inside
    /// a cell can find the character under it (selecting and copying).
    pub cells: Vec<CellText>,
    /// A callout's body lines as drawn (block-relative), by body index, so
    /// presses reach the embeds in them.
    pub body_lines: Vec<(Point<Pixels>, Rc<LineLayout>)>,
    /// A table wider than the note: its grid scrolls sideways. Items,
    /// targets, links and cells are laid out on the whole grid; painting and
    /// the methods here shift them by the offset.
    pub scroll: Option<TableScroll>,
}

/// A table grid wider than the note's column (`overflow-x: auto` on
/// `.lp-table`): the grid's width, the width shown, the band of the block it
/// occupies (the tools below it stay put), how many of `items` are the
/// grid's, and the offset, shared with every later layout of the table.
#[derive(Clone, Debug)]
pub struct TableScroll {
    pub content: Pixels,
    pub viewport: Pixels,
    pub top: Pixels,
    pub bottom: Pixels,
    pub grid_items: usize,
    pub offset: Rc<std::cell::Cell<Pixels>>,
}

impl TableScroll {
    pub fn max_offset(&self) -> Pixels {
        (self.content - self.viewport).max(px(0.))
    }

    /// Scrolls by `delta`; whether the offset moved.
    pub fn scroll_by(&self, delta: Pixels) -> bool {
        let before = self.offset.get();
        let after = (before + delta).max(px(0.)).min(self.max_offset());
        self.offset.set(after);
        after != before
    }

    fn in_band(&self, point: Point<Pixels>) -> bool {
        point.y >= self.top && point.y <= self.bottom + px(8.)
    }
}

thread_local! {
    /// Each table's sideways offset, by where it starts and its header, so
    /// it survives the table being laid out again (typing in a cell).
    static TABLE_OFFSETS: std::cell::RefCell<std::collections::HashMap<(u32, u64), Rc<std::cell::Cell<Pixels>>>> = Default::default();
}

/// A table cell's drawn text: its cell, where the text starts, and its
/// layout (offsets into the cell's shown text, `TableSpec::rows`).
#[derive(Clone, Debug)]
pub struct CellText {
    pub row: usize,
    pub column: usize,
    pub cell: Bounds<Pixels>,
    pub text_origin: Point<Pixels>,
    pub layout: Rc<LineLayout>,
}

impl CellText {
    /// The offset in the cell's shown text under `point` (block-relative),
    /// clamped into the cell.
    pub fn offset_at(&self, point: Point<Pixels>) -> u32 {
        let local = point - self.text_origin;
        let x = local.x.max(px(0.));
        let y = local.y.max(px(0.)).min((self.layout.height - px(1.)).max(px(0.)));
        self.layout.source_at(x, y)
    }
}

impl BlockLayout {
    /// The sideways shift of the grid at `point` (block-relative): minus the
    /// offset inside a scrolled grid's band, else nothing.
    pub fn shift_at(&self, point: Point<Pixels>) -> Pixels {
        match &self.scroll {
            Some(scroll) if scroll.in_band(point) => -scroll.offset.get(),
            _ => px(0.),
        }
    }

    /// The grid's own sideways shift (for its cells and the cell being
    /// edited): minus the offset.
    pub fn grid_shift(&self) -> Pixels {
        self.scroll.as_ref().map_or(px(0.), |s| -s.offset.get())
    }

    /// `point` (block-relative, as drawn) in the grid's own coordinates.
    pub fn to_grid(&self, point: Point<Pixels>) -> Point<Pixels> {
        gpui::point(point.x - self.shift_at(point), point.y)
    }

    /// The table cell nearest `point` (block-relative): the one under it,
    /// or in its row (or the nearest row) the nearest by column.
    pub fn cell_near(&self, point: Point<Pixels>) -> Option<&CellText> {
        let point = self.to_grid(point);
        if let Some(cell) = self.cells.iter().find(|c| c.cell.contains(&point)) {
            return Some(cell);
        }
        let distance = |lo: Pixels, hi: Pixels, v: Pixels| {
            if v < lo {
                lo - v
            } else if v > hi {
                v - hi
            } else {
                px(0.)
            }
        };
        self.cells.iter().min_by(|a, b| {
            let key = |c: &CellText| (distance(c.cell.top(), c.cell.bottom(), point.y), distance(c.cell.left(), c.cell.right(), point.x));
            key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    /// The link under `point` (block-relative), if any.
    pub fn link_at(&self, point: Point<Pixels>) -> Option<&str> {
        let point = self.to_grid(point);
        self.links.iter().find(|(bounds, _)| bounds.contains(&point)).map(|(_, target)| target.as_str())
    }

    /// What a click at `point` (block-relative) does.
    pub fn target_at(&self, point: Point<Pixels>) -> Option<Target> {
        let point = self.to_grid(point);
        self.targets.iter().find(|(bounds, _)| bounds.contains(&point)).map(|(_, target)| *target)
    }
}

/// Where `shown` offset `offset` of a table cell falls in its source
/// `raw` (which starts at the cell): a shown `|` is `\|` there.
pub fn cell_source_offset(shown: &str, raw: &str, offset: usize) -> usize {
    let mut at = 0;
    for (index, c) in shown.char_indices() {
        if index >= offset {
            break;
        }
        at += if c == '|' && raw.get(at..).is_some_and(|r| r.starts_with("\\|")) { 2 } else { c.len_utf8() };
    }
    at.min(raw.len())
}

/// The inverse of [`cell_source_offset`]: the shown offset of source
/// offset `source` (within the cell), clamped to the shown text.
pub fn cell_shown_offset(shown: &str, raw: &str, source: usize) -> usize {
    let mut at = 0;
    for (index, c) in shown.char_indices() {
        if at >= source {
            return index;
        }
        at += if c == '|' && raw.get(at..).is_some_and(|r| r.starts_with("\\|")) { 2 } else { c.len_utf8() };
    }
    shown.len()
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Hsla::from(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a })
}

/// The type's colour and icon (`callouts.css`, `Callout.tsx`).
pub fn callout_look(style: &str, kind: &str) -> ((u8, u8, u8), &'static str) {
    let rgb = match style {
        "abstract" | "tip" => (83, 223, 221),
        "success" => (68, 207, 110),
        "question" | "warning" => (233, 151, 63),
        "failure" | "danger" | "bug" => (251, 70, 76),
        "example" => (168, 130, 255),
        "quote" => (158, 158, 158),
        _ => (2, 122, 255),
    };
    let icon = match kind {
        "abstract" => "icons/clipboard-list.svg",
        "info" => "icons/info.svg",
        "todo" => "icons/circle-check.svg",
        "tip" => "icons/flame.svg",
        "success" => "icons/check.svg",
        "question" => "icons/circle-question-mark.svg",
        "warning" => "icons/triangle-alert.svg",
        "failure" => "icons/x.svg",
        "danger" => "icons/zap.svg",
        "bug" => "icons/bug.svg",
        "example" => "icons/list.svg",
        "quote" => "icons/quote.svg",
        _ => "icons/pencil.svg",
    };
    (rgb, icon)
}

/// Formulas in a snippet (a table cell, a callout's title or body) as
/// replacements on their lines, as `NoteEditor::apply_math` makes them on a
/// note's own lines; [`typeset`] lays them out with the block. A `$$` block
/// or a formula across lines stays source.
pub fn snippet_formulas(text: &str, tree: &markdown::Tree, lines: &[std::ops::Range<u32>], split: &mut [LineDecorations]) {
    for region in live_preview::math_regions(text, tree) {
        let first = lines.partition_point(|line| line.end < region.from);
        let (Some(line), Some(decorations)) = (lines.get(first), split.get_mut(first)) else { continue };
        if region.block || region.to > line.end {
            continue;
        }
        let (from, to) = (region.from - line.start, region.to - line.start);
        decorations.replacements.retain(|r| r.to <= from || r.from >= to);
        decorations.marks.retain(|m| m.to <= from || m.from >= to);
        let at = decorations.replacements.partition_point(|r| r.from < from);
        let widget = live_preview::Widget::Math { source: region.source, display: region.display };
        decorations.replacements.insert(at, live_preview::Replacement { from, to, widget: Some(widget) });
    }
}

/// `decorations` with their formulas ([`snippet_formulas`]) laid out for
/// text of `text_size` in `color` (`.note-math .katex { font-size: 1.1em }`
/// of the cell's or callout's text, in its colour).
fn typeset(decorations: &LineDecorations, text_size: Pixels, color: Hsla, theme: &Theme, window: &mut Window) -> LineDecorations {
    let mut decorations = decorations.clone();
    let formulas: Vec<(u32, &str, bool)> = decorations
        .replacements
        .iter()
        .filter_map(|r| match &r.widget {
            Some(live_preview::Widget::Math { source, display }) => Some((r.from, source.as_str(), *display)),
            _ => None,
        })
        .collect();
    if formulas.is_empty() {
        return decorations;
    }
    let math = super::math::with_shared(|cache| {
        cache.set_error_style(super::math::ErrorStyle { body_family: theme.body_family.clone(), ..Default::default() });
        formulas.into_iter().map(|(from, source, display)| (from, cache.layout(source, display, text_size, color, window))).collect()
    });
    decorations.math = math;
    decorations
}

/// Lays out a block `width` wide.
pub fn layout_block(spec: &BlockSpec, width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> BlockLayout {
    match &spec.kind {
        BlockKind::Table(table) => layout_table(table, spec.from, width, theme, metrics, window),
        BlockKind::Callout(callout) => layout_callout(callout, width, theme, metrics, window),
        BlockKind::Math { layout, text_size, caret } => {
            // `.note-math.math-display` with `.katex-display`, centred.
            let height = layout.block_height(*text_size);
            let origin = layout.block_origin(point(px(0.), px(0.)), width, *text_size);
            BlockLayout {
                height,
                items: vec![Item::Math { origin, layout: layout.clone() }],
                targets: vec![(Bounds::new(point(px(0.), px(0.)), size(width, height)), Target::Source(*caret))],
                editing: None,
                links: Vec::new(),
                cells: Vec::new(),
                body_lines: Vec::new(),
                scroll: None,
            }
        }
        BlockKind::Live { height, .. } => BlockLayout {
            // Room only: the note editor paints the view in it.
            height: px(*height + super::diagram::MARGIN * 2.),
            items: Vec::new(),
            targets: Vec::new(),
            editing: None,
            links: Vec::new(),
            cells: Vec::new(),
            body_lines: Vec::new(),
            scroll: None,
        },
        BlockKind::Diagram { image, natural, caret } => {
            // Centred, at its own size or narrowed to the column.
            let margin = px(super::diagram::MARGIN);
            let scale = (f32::from(width) / natural.0).min(1.);
            let shown = size(px(natural.0 * scale), px(natural.1 * scale));
            let origin = point((width - shown.width) / 2., margin);
            let height = shown.height + margin * 2.;
            BlockLayout {
                height,
                items: vec![Item::Image { bounds: Bounds::new(origin, shown), image: image.clone() }],
                targets: vec![(Bounds::new(origin, shown), Target::Source(*caret))],
                editing: None,
                links: Vec::new(),
                cells: Vec::new(),
                body_lines: Vec::new(),
                scroll: None,
            }
        }
    }
}

/// A table cell's padding above and below its text.
const CELL_PAD_Y: f32 = 6.;
/// A chat table's cell padding above and below (T3's `0.45rem`).
const CHAT_CELL_PAD_Y: f32 = 7.;
/// Room under a chat table for its copy button: a 20 px button 4 px below.
pub const CHAT_TABLE_TOOLS: f32 = 26.;
/// The narrowest a column of long text gets before the table scrolls
/// sideways instead: room for a few words a line.
const MIN_TEXT_COLUMN: f32 = 140.;
/// A long column's width in a table that scrolls sideways anyway.
const SCROLLED_COLUMN: f32 = 260.;
/// Room under a scrolled grid for its position bar.
const SCROLL_BAR_GAP: f32 = 8.;

fn layout_table(table: &TableSpec, from: u32, width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> BlockLayout {
    // A chat reply's table (T3 Code's `.chat-markdown table`, upstream
    // 67eebaca2): body-sized text, rules between rows only, no header fill,
    // the outer columns flush with the text, its copy button under it.
    let rules = metrics.chat && table.read_only;
    let cell_metrics = if rules {
        Metrics { font_size: metrics.font_size, line_height: metrics.line_height, ..metrics }
    } else {
        Metrics { font_size: metrics.font_size * 0.95, line_height: metrics.font_size * 0.95 * 1.5, ..metrics }
    };
    let pad_y = if rules { CHAT_CELL_PAD_Y } else { CELL_PAD_Y };
    let rows: Vec<Vec<(String, LineDecorations)>> = table
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|(text, decorations)| (text.clone(), typeset(decorations, cell_metrics.font_size, theme.text, theme, window)))
                .collect()
        })
        .collect();
    let columns = table.align.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return BlockLayout {
            height: px(0.),
            items: Vec::new(),
            targets: Vec::new(),
            editing: None,
            links: Vec::new(),
            cells: Vec::new(),
            body_lines: Vec::new(),
            scroll: None,
        };
    }
    // Natural column widths: the widest cell on one line, plus padding;
    // and minimum widths: the longest word, so short columns don't wrap
    // while a long one can give up room.
    // Columns are at least 48px, not the Electron table's 100px
    // (`min-width`), so short columns ("#", "LC") leave room for long ones.
    let wide = px(100_000.);
    let mut natural = vec![px(48.); columns];
    let mut minimum = vec![px(48.); columns];
    for (row_index, row) in rows.iter().enumerate() {
        for (column, (text, decorations)) in row.iter().enumerate() {
            // Measure as drawn: the header is semibold.
            let mut decorations = decorations.clone();
            decorations.strong = row_index == 0;
            let line = layout::layout_line(text, &decorations, wide, theme, cell_metrics, window);
            let content = line.rows[0].fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.));
            natural[column] = natural[column].max(content + px(24.) + px(1.));
            // The rendered text's longest word (rendered links show their
            // labels, so this reads the laid-out fragments' text).
            let rendered: String = line
                .rows
                .iter()
                .flat_map(|r| r.fragments.iter())
                .filter_map(|f| match &f.kind {
                    layout::FragmentKind::Text(shaped) => Some(shaped.text.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(word) = rendered.split_whitespace().max_by_key(|w| w.chars().count()) {
                let plain = LineDecorations { strong: row_index == 0, ..Default::default() };
                let word = layout::layout_line(word, &plain, wide, theme, cell_metrics, window);
                let width = word.rows[0].fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.));
                minimum[column] = minimum[column].max(width + px(24.) + px(1.));
            }
            // A formula doesn't break, so its column is at least as wide.
            for fragment in line.rows.iter().flat_map(|r| r.fragments.iter()) {
                if let layout::FragmentKind::Math(math) = &fragment.kind {
                    minimum[column] = minimum[column].max(math.width + px(24.) + px(1.));
                }
            }
        }
    }
    // A readable floor: the longest word, and a column of long text keeps
    // room for a few words a line (wrapping a sentence into a 60px column,
    // or inside its words, is worse than scrolling sideways).
    for column in 0..columns {
        minimum[column] = minimum[column].max(px(MIN_TEXT_COLUMN)).min(natural[column]);
    }
    let total: Pixels = natural.iter().copied().fold(px(0.), |a, b| a + b);
    let available = width.max(px(240.));
    let least: Pixels = minimum.iter().copied().fold(px(0.), |a, b| a + b);
    // Wider than the note even at the floors: the grid scrolls sideways
    // (a chat reply, which can't, still shrinks to fit).
    let scrolls = !table.read_only && least > available;
    let widths: Vec<Pixels> = if scrolls {
        // Each column at its floor, or its line up to a comfortable width.
        (0..columns).map(|c| minimum[c].max(natural[c].min(px(SCROLLED_COLUMN)))).collect()
    } else if total > available && least <= available {
        // Columns whose line fits in an even share of what's left keep it
        // whole, so short columns ("Thu Oct 8") never wrap; then, as a
        // browser shares an auto-layout table, the long columns keep their
        // longest word and split the rest by how much more they'd like.
        let mut widths = vec![None; columns];
        let mut left = available;
        loop {
            let open: Vec<usize> = (0..columns).filter(|&c| widths[c].is_none()).collect();
            if open.is_empty() {
                break;
            }
            let share = left / open.len() as f32;
            let fitting: Vec<usize> = open.iter().copied().filter(|&c| natural[c] <= share).collect();
            if fitting.is_empty() {
                let floor: Pixels = open.iter().map(|&c| minimum[c]).fold(px(0.), |a, b| a + b);
                let wanted: Pixels = open.iter().map(|&c| natural[c] - minimum[c]).fold(px(0.), |a, b| a + b);
                let extra = (left - floor).max(px(0.));
                for &c in &open {
                    let more = if wanted > px(0.) { extra * ((natural[c] - minimum[c]) / wanted) } else { extra / open.len() as f32 };
                    widths[c] = Some(minimum[c] + more);
                }
                break;
            }
            for c in fitting {
                widths[c] = Some(natural[c]);
                left -= natural[c];
            }
        }
        widths.into_iter().map(|w| w.unwrap_or(px(48.))).collect()
    } else if total > available {
        // Even the longest words don't fit: shrink every column, wrapping
        // inside words (`overflow-wrap: anywhere`).
        natural.iter().map(|w| (*w * (available / total)).max(px(60.))).collect()
    } else {
        let minimum = px(240.);
        if total < minimum { natural.iter().map(|w| *w * (minimum / total)).collect() } else { natural }
    };
    let mut items = Vec::new();
    let mut targets = Vec::new();
    let mut active_cell = None;
    let mut links = Vec::new();
    let mut cell_texts = Vec::new();
    // A chat table keeps 2 px above its header: a press at its very top
    // selects from the table's start (`MessageDoc::offset_at`).
    let top = if rules { px(2.) } else { px(12.) };
    let mut y = top;
    let table_width: Pixels = widths.iter().copied().fold(px(0.), |a, b| a + b);
    // In a scrolled grid the cell being edited may reach to the grid's end.
    let width = if scrolls { table_width.max(width) } else { width };
    for (row_index, row) in rows.iter().enumerate() {
        // Lay out the row's cells to find its height.
        let mut cells = Vec::with_capacity(columns);
        // Rows fit their text with 6px above and below (denser than the
        // Electron table's 44px minimum and 8px, at Macklin's request).
        let mut row_height = px(0.);
        for column in 0..columns {
            let active = table.active.as_ref().filter(|a| a.row == row_index && a.column == column);
            let (text, decorations) = match active {
                // The active cell shows its text as typed, like the textarea.
                Some(active) => (active.value.as_str(), LineDecorations::default()),
                None => row.get(column).map(|(t, d)| (t.as_str(), d.clone())).unwrap_or(("", LineDecorations::default())),
            };
            let mut decorations = decorations;
            decorations.strong = row_index == 0;
            let line = Rc::new(layout::layout_line(
                text,
                &decorations,
                // A pixel of slack, so a cell sized to its text doesn't wrap
                // on rounding.
                (widths[column] - px(24.) + px(1.)).max(px(20.)),
                theme,
                cell_metrics,
                window,
            ));
            // The cell being edited keeps the row at its rendered height;
            // its text shows in a box over the row (below).
            let measured = if active.is_some() {
                let (text, decorations) = row.get(column).map(|(t, d)| (t.as_str(), d.clone())).unwrap_or(("", LineDecorations::default()));
                let decorations = LineDecorations { strong: row_index == 0, ..decorations };
                layout::layout_line(text, &decorations, (widths[column] - px(24.) + px(1.)).max(px(20.)), theme, cell_metrics, window)
                    .height
            } else {
                line.height
            };
            row_height = row_height.max(measured + px(pad_y * 2.) + px(1.));
            cells.push((line, decorations));
        }
        let mut x = px(0.);
        for (column, (line, decorations)) in cells.into_iter().enumerate() {
            let cell = Bounds::new(point(x, y), size(widths[column], row_height));
            if row_index == 0 && !rules {
                items.push(Item::Rect { bounds: cell, color: theme.code_background, radius: px(0.) });
            }
            let content_width =
                line.rows.iter().map(|r| r.fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.))).fold(px(0.), |a, b| a.max(b));
            let inner = widths[column] - px(24.);
            let offset = match table.align.get(column) {
                Some(TableAlignment::Center) => ((inner - content_width) / 2.).max(px(0.)),
                Some(TableAlignment::Right) => (inner - content_width).max(px(0.)),
                _ => px(0.),
            };
            let inset = if rules && column == 0 { px(0.) } else { px(12.) };
            let text_origin = point(x + inset + offset, y + px(pad_y));
            let is_active = table.active.as_ref().is_some_and(|a| a.row == row_index && a.column == column);
            if is_active {
                // A spreadsheet's editor: the typed text on one line, its box
                // reaching right over the next cells up to the note's width,
                // wrapping only beyond that; the row keeps its height.
                let typed = table.active.as_ref().map(|a| a.value.as_str()).unwrap_or("");
                let plain = LineDecorations { strong: row_index == 0, ..Default::default() };
                let one_line = layout::layout_line(typed, &plain, wide, theme, cell_metrics, window);
                let typed_width = one_line.rows[0].fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.));
                let room = (width - x - px(24.)).max(widths[column] - px(24.));
                let inner = typed_width.max(widths[column] - px(24.)).min(room) + px(1.);
                let line = Rc::new(layout::layout_line(typed, &plain, inner, theme, cell_metrics, window));
                let height = (line.height + px(pad_y * 2.)).max(row_height);
                let editor = Bounds::new(point(x, y), size(inner + px(24.), height));
                let background = if row_index == 0 { theme.code_background } else { theme.surface };
                active_cell = Some((editor, point(x + px(12.), y + px(pad_y)), line, background));
                x += widths[column];
                targets.push((cell, Target::Cell { row: row_index, column }));
                continue;
            } else {
                link_areas(&line, &decorations, text_origin, &mut links);
            }
            cell_texts.push(CellText { row: row_index, column, cell, text_origin, layout: line.clone() });
            items.push(Item::Line { origin: text_origin, layout: line });
            targets.push((cell, Target::Cell { row: row_index, column }));
            x += widths[column];
        }
        y += row_height;
    }
    let bottom = y;
    if rules {
        // A rule under the header and under each row.
        let rule = theme.border.opacity(0.6);
        let mut row_y = top;
        for _ in &table.rows {
            let next = targets
                .iter()
                .filter(|(b, t)| b.top() == row_y && matches!(t, Target::Cell { .. }))
                .map(|(b, _)| b.size.height)
                .next()
                .unwrap_or(px(44.));
            row_y += next;
            items.push(Item::Rect {
                bounds: Bounds::new(point(px(0.), row_y - px(1.)), size(table_width, px(1.))),
                color: rule,
                radius: px(0.),
            });
        }
        // Room under it for the copy button (the chat's block actions).
        return BlockLayout {
            height: bottom + px(CHAT_TABLE_TOOLS),
            items,
            targets: Vec::new(),
            editing: None,
            links,
            cells: cell_texts,
            body_lines: Vec::new(),
            scroll: None,
        };
    }
    // The grid: 1px borders around every cell (`border-collapse`).
    let mut x = px(0.);
    for width in widths.iter().chain(std::iter::once(&px(0.))) {
        items.push(Item::Rect {
            bounds: Bounds::new(point(x, top), size(px(1.), bottom - top + px(1.))),
            color: theme.border,
            radius: px(0.),
        });
        x += *width;
    }
    let mut row_y = top;
    items.push(Item::Rect {
        bounds: Bounds::new(point(px(0.), row_y), size(table_width + px(1.), px(1.))),
        color: theme.border,
        radius: px(0.),
    });
    for (index, _) in table.rows.iter().enumerate() {
        let next = targets
            .iter()
            .filter(|(b, t)| b.top() == row_y && matches!(t, Target::Cell { .. }))
            .map(|(b, _)| b.size.height)
            .next()
            .unwrap_or(px(44.));
        row_y += next;
        let _ = index;
        items.push(Item::Rect {
            bounds: Bounds::new(point(px(0.), row_y), size(table_width + px(1.), px(1.))),
            color: theme.border,
            radius: px(0.),
        });
    }
    // The cell being edited, over the grid and the cells it reaches across.
    let editing = active_cell.map(|(cell, text_origin, layout, background)| {
        // Its text is painted by the editor, over its selection.
        items.push(Item::Rect { bounds: cell, color: background, radius: px(0.) });
        items.push(Item::Outline { bounds: cell, color: theme.link });
        EditingCell { cell, text_origin, layout }
    });
    if table.read_only {
        // `.chat-table`'s margin below.
        return BlockLayout {
            height: bottom + px(1.) + px(8.),
            items,
            targets: Vec::new(),
            editing,
            links,
            cells: cell_texts,
            body_lines: Vec::new(),
            scroll: None,
        };
    }
    let scroll = scrolls.then(|| {
        let header = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (text, _) in rows.first().into_iter().flatten() {
                text.hash(&mut h);
            }
            h.finish()
        };
        let offset = TABLE_OFFSETS.with(|offsets| offsets.borrow_mut().entry((from, header)).or_default().clone());
        let scroll = TableScroll {
            content: table_width + px(1.),
            viewport: available,
            top,
            bottom: bottom + px(1.),
            grid_items: items.len(),
            offset,
        };
        // Keep the offset in range, and the cell being edited in view.
        let mut at = scroll.offset.get().min(scroll.max_offset());
        if let Some(editing) = &editing {
            let (left, right) = (editing.cell.left(), editing.cell.right().min(editing.cell.left() + available));
            if left < at {
                at = left;
            } else if right > at + available {
                at = right - available;
            }
        }
        scroll.offset.set(at.max(px(0.)).min(scroll.max_offset()));
        scroll
    });

    // The tools under the grid (`.table-tools`: 12px, muted, 28px buttons
    // with 14px icons): Add row, Add column, Edit table source.
    // (A scrolled grid's position bar sits in the gap: `paint_block`.)
    let tools_top = bottom + px(1.) + px(3.) + if scroll.is_some() { px(SCROLL_BAR_GAP) } else { px(0.) };
    let tool_metrics = Metrics { font_size: px(12.), line_height: px(18.), ..metrics };
    let mut tool_x = px(0.);
    for (icon, label, target) in [
        ("icons/plus.svg", "Add row", Target::AddRow),
        ("icons/columns-3.svg", "Add column", Target::AddColumn),
        ("icons/code-xml.svg", "", Target::TableSource),
    ] {
        let text = Rc::new(layout::layout_line(
            label,
            &LineDecorations { color: Some(theme.muted), ..Default::default() },
            px(400.),
            theme,
            tool_metrics,
            window,
        ));
        let text_width = text.rows[0].fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.));
        let width = px(7.) + px(14.) + if label.is_empty() { px(0.) } else { px(6.) + text_width } + px(7.);
        let button = Bounds::new(point(tool_x, tools_top), size(width, px(28.)));
        items.push(Item::Icon {
            bounds: Bounds::new(point(tool_x + px(7.), tools_top + px(7.)), size(px(crate::icons::NAV), px(crate::icons::NAV))),
            path: icon,
            color: theme.muted,
        });
        if !label.is_empty() {
            items.push(Item::Line { origin: point(tool_x + px(27.), tools_top + px(5.)), layout: text });
        }
        targets.push((button, target));
        tool_x += width + px(4.);
    }
    BlockLayout { height: tools_top + px(28.) + px(18.), items, targets, editing, links, cells: cell_texts, body_lines: Vec::new(), scroll }
}

/// A laid-out line's rendered links, where a click follows them, at the
/// line's block-relative `origin`.
fn link_areas(line: &LineLayout, decorations: &LineDecorations, origin: Point<Pixels>, links: &mut Vec<(Bounds<Pixels>, String)>) {
    for row in &line.rows {
        for fragment in &row.fragments {
            let layout::SourceMap::Atomic { from, .. } = fragment.source else { continue };
            let target = decorations.replacements.iter().find(|r| r.from == from).and_then(|r| match &r.widget {
                Some(live_preview::Widget::Link { target, .. }) => Some(target.clone()),
                _ => None,
            });
            if let Some(target) = target {
                let at = point(origin.x + fragment.x, origin.y + row.y);
                links.push((Bounds::new(at, size(fragment.width, row.height)), target));
            }
        }
    }
}

fn layout_callout(callout: &CalloutSpec, width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> BlockLayout {
    let (r, g, b) = callout.rgb;
    let color = rgba(r, g, b, 1.);
    let margin = metrics.font_size;
    let panel_x = px(0.);
    let panel_width = width;
    let inner_x = panel_x + px(16.);
    let inner_width = (panel_width - px(32.)).max(px(40.));
    let mut items = Vec::new();
    let mut targets = Vec::new();
    let panel_top = margin;
    let mut y = panel_top + px(12.);
    // Title: icon, text, fold chevron.
    items.push(Item::Icon {
        bounds: Bounds::new(point(inner_x, y + px(3.)), size(px(crate::icons::CALLOUT), px(crate::icons::CALLOUT))),
        path: callout.icon,
        color,
    });
    let title_decorations = typeset(&callout.title_decorations, metrics.font_size, color, theme, window);
    let title = Rc::new(layout::layout_line(
        &callout.title,
        &LineDecorations { strong: true, color: Some(color), ..title_decorations },
        inner_width - px(26.) - if callout.foldable { px(26.) } else { px(0.) },
        theme,
        metrics,
        window,
    ));
    let title_width = title.rows[0].fragments.last().map(|f| f.x + f.width).unwrap_or(px(0.));
    // Links in the title and body are followed, as `MarkdownView`'s are.
    let mut links = Vec::new();
    link_areas(&title, &callout.title_decorations, point(inner_x + px(26.), y), &mut links);
    items.push(Item::Line { origin: point(inner_x + px(26.), y), layout: title.clone() });
    if callout.foldable {
        items.push(Item::Icon {
            bounds: Bounds::new(
                point(inner_x + px(26.) + title_width + px(8.), y + px(3.)),
                size(px(crate::icons::CALLOUT), px(crate::icons::CALLOUT)),
            ),
            path: if callout.collapsed { "icons/chevron-right.svg" } else { "icons/chevron-down.svg" },
            color,
        });
    }
    let title_start = callout.title_from;
    y += title.height;
    let mut body_lines = Vec::new();
    if !callout.collapsed && !callout.body.is_empty() {
        y += px(12.);
        for (text, decorations, source) in &callout.body {
            let decorations = &typeset(decorations, metrics.font_size, theme.text, theme, window);
            let line = Rc::new(layout::layout_line(text, decorations, inner_width, theme, metrics, window));
            targets.push((Bounds::new(point(panel_x, y), size(panel_width, line.height)), Target::Source(*source)));
            link_areas(&line, decorations, point(inner_x, y), &mut links);
            items.push(Item::Line { origin: point(inner_x, y), layout: line.clone() });
            body_lines.push((point(inner_x, y), line.clone()));
            y += line.height;
        }
    }
    y += px(12.);
    let panel = Bounds::new(point(panel_x, panel_top), size(panel_width, y - panel_top));
    items.insert(0, Item::Rect { bounds: panel, color: rgba(r, g, b, 0.1), radius: px(4.) });
    // The title row reveals at the callout's start.
    targets.insert(0, (Bounds::new(point(panel_x, panel_top), size(panel_width, px(12.) + title.height)), Target::Source(title_start)));
    BlockLayout { height: y + margin, items, targets, editing: None, links, cells: Vec::new(), body_lines, scroll: None }
}

/// Paints a block at `origin` (window coordinates).
pub fn paint_block(origin: Point<Pixels>, block: &BlockLayout, theme: &Theme, window: &mut Window, cx: &mut gpui::App) {
    // A scrolled grid: its items shifted by the offset and clipped to the
    // note's column; then its position bar under it.
    let scroll = block.scroll.as_ref();
    let clip = scroll.map(|s| gpui::ContentMask { bounds: Bounds::new(origin, size(s.viewport + px(1.), block.height)) });
    for (index, item) in block.items.iter().enumerate() {
        let shifted = scroll.is_some_and(|s| index < s.grid_items);
        let origin = if shifted { origin - point(scroll.map_or(px(0.), |s| s.offset.get()), px(0.)) } else { origin };
        let mask = if shifted { clip.clone() } else { None };
        window.with_content_mask(mask, |window| paint_item(origin, item, theme, window, cx));
    }
    if let Some(scroll) = scroll {
        let track = scroll.viewport;
        let thumb = (track * (scroll.viewport / scroll.content)).max(px(32.));
        let at = if scroll.max_offset() > px(0.) { (track - thumb) * (scroll.offset.get() / scroll.max_offset()) } else { px(0.) };
        let y = origin.y + scroll.bottom + px(3.);
        window.paint_quad(gpui::quad(
            Bounds::new(point(origin.x, y), size(track, px(4.))),
            px(2.),
            theme.code_background,
            px(0.),
            gpui::transparent_black(),
            Default::default(),
        ));
        window.paint_quad(gpui::quad(
            Bounds::new(point(origin.x + at, y), size(thumb, px(4.))),
            px(2.),
            theme.border,
            px(0.),
            gpui::transparent_black(),
            Default::default(),
        ));
    }
}

fn paint_item(origin: Point<Pixels>, item: &Item, theme: &Theme, window: &mut Window, cx: &mut gpui::App) {
    {
        match item {
            Item::Rect { bounds, color, radius } => {
                window.paint_quad(gpui::quad(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    *radius,
                    *color,
                    px(0.),
                    gpui::transparent_black(),
                    Default::default(),
                ));
            }
            Item::Outline { bounds, color } => {
                window.paint_quad(gpui::quad(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    px(0.),
                    gpui::transparent_black(),
                    px(2.),
                    *color,
                    Default::default(),
                ));
            }
            Item::Line { origin: at, layout } => {
                super::view::paint_line_content(origin + *at, layout, theme, window, cx);
            }
            Item::Math { origin: at, layout } => super::math::paint(layout, origin + *at, window),
            Item::Image { bounds, image } => {
                let bounds = Bounds::new(origin + bounds.origin, bounds.size);
                let _ = window.paint_image(bounds, bounds, gpui::Corners::default(), image.clone(), 0, false);
            }
            Item::Icon { bounds, path, color } => {
                let _ = window.paint_svg(
                    Bounds::new(origin + bounds.origin, bounds.size),
                    (*path).into(),
                    None,
                    gpui::TransformationMatrix::unit(),
                    *color,
                    cx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_offsets_step_over_escaped_pipes() {
        let (shown, raw) = ("a|b c", "a\\|b c | next");
        assert_eq!(cell_source_offset(shown, raw, 1), 1);
        assert_eq!(cell_source_offset(shown, raw, 2), 3);
        assert_eq!(cell_source_offset(shown, raw, shown.len()), 6);
        assert_eq!(cell_shown_offset(shown, raw, 3), 2);
        assert_eq!(cell_shown_offset(shown, raw, 6), 5);
    }
}
