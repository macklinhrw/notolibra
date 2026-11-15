//! What a frame draws (`Snapshot`): the visible rows as runs of one style,
//! background boxes, the selection and the cursor, with colours resolved
//! from the theme and xterm.js's default palette, as the Electron terminal
//! shows them (`src/terminal/TerminalPane.tsx`'s `theme()`). They are read
//! from Ghostty's render state (`ghostty_render_state_*`, as T3 Code's
//! `core.ts` reads it): only the rows Ghostty marks dirty are read again.

use crate::ffi::*;
use crate::vt::Vt;

/// A colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// The colours a terminal draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// `--note-text`.
    pub foreground: Rgb,
    /// `--note-surface`.
    pub background: Rgb,
    /// `--note-caret`.
    pub cursor: Rgb,
    /// The text under a block cursor (`cursorAccent`: `--note-surface`).
    pub cursor_text: Rgb,
    /// The 16 ANSI colours.
    pub ansi: [Rgb; 16],
}

const fn rgb(value: u32) -> Rgb {
    Rgb { r: (value >> 16) as u8, g: (value >> 8) as u8, b: value as u8 }
}

/// xterm.js's `DEFAULT_ANSI_COLORS` (the Tango palette), which the Electron
/// terminal keeps: its theme sets only the background, foreground, cursor
/// and selection.
pub const XTERM_ANSI: [Rgb; 16] = [
    rgb(0x2e3436),
    rgb(0xcc0000),
    rgb(0x4e9a06),
    rgb(0xc4a000),
    rgb(0x3465a4),
    rgb(0x75507b),
    rgb(0x06989a),
    rgb(0xd3d7cf),
    rgb(0x555753),
    rgb(0xef2929),
    rgb(0x8ae234),
    rgb(0xfce94f),
    rgb(0x729fcf),
    rgb(0xad7fa8),
    rgb(0x34e2e2),
    rgb(0xeeeeec),
];

impl Palette {
    /// A colour from the 256 (xterm's 6×6×6 cube and 24 greys above the 16).
    pub fn indexed(&self, index: u8) -> Rgb {
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let i = index - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb { r: level(i / 36), g: level((i / 6) % 6), b: level(i % 6) }
            }
            _ => {
                let v = 8 + (index - 232) * 10;
                Rgb { r: v, g: v, b: v }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Block,
    /// A block outline: the cursor of an unfocused terminal.
    Hollow,
    Underline,
    Beam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub kind: CursorKind,
    /// Over a wide character: two cells.
    pub wide: bool,
    /// The character under it, for drawing in the cursor's text colour.
    pub ch: char,
}

/// Text in one style, starting at `column` and covering `cells` cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub column: usize,
    pub cells: usize,
    pub text: String,
    pub color: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Drawn at half opacity, as xterm.js draws `DIM`.
    pub dim: bool,
    /// Only ASCII in single cells, so the font's advances keep to the grid.
    /// Other characters (wide ones, symbols from fallback fonts) get a run
    /// each, placed at their own column.
    pub ascii: bool,
}

/// A row's background where it isn't the terminal's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub column: usize,
    pub cells: usize,
    pub color: Rgb,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub runs: Vec<Run>,
    pub fills: Vec<Fill>,
    /// The row's text, one entry per cell (wide characters' spacers empty),
    /// for links and hit tests.
    pub text: String,
    /// The row soft-wraps: its text goes on in the next row (a long URL).
    pub wrapped: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub columns: usize,
    pub lines: usize,
    pub rows: Vec<Row>,
    /// Selected cells per visible row: `(row, first column, end column)`.
    pub selection: Vec<(usize, usize, usize)>,
    pub cursor: Option<Cursor>,
    /// How far the view is scrolled up into the scrollback, in lines.
    pub display_offset: usize,
    /// Lines of scrollback above the screen.
    pub history: usize,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub mouse_reporting: bool,
    pub sgr_mouse: bool,
    pub alt_screen: bool,
    pub alternate_scroll: bool,
}

/// What a frame reads from the terminal itself, under its lock.
pub(crate) struct Modes {
    pub scrollbar: GhosttyTerminalScrollbar,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub mouse_reporting: bool,
    pub sgr_mouse: bool,
    pub alt_screen: bool,
    pub alternate_scroll: bool,
}

impl Modes {
    pub fn read(vt: &Vt) -> Modes {
        Modes {
            scrollbar: vt.scrollbar(),
            app_cursor: vt.mode(1),
            bracketed_paste: vt.mode(2004),
            mouse_reporting: vt.mouse_tracking(),
            sgr_mouse: vt.mode(1006),
            alt_screen: vt.alt_screen(),
            alternate_scroll: vt.mode(1007),
        }
    }
}

/// A row as last read, with which of its cells hold wide characters.
#[derive(Clone, Default)]
struct Cached {
    row: Row,
    wide: Vec<bool>,
}

/// Ghostty's render state for one terminal, and the rows read from it.
pub(crate) struct Renderer {
    state: GhosttyRenderState,
    rows: GhosttyRenderStateRowIterator,
    cells: GhosttyRenderStateRowCells,
    cache: Vec<Cached>,
    columns: usize,
    /// Read every row next time (the palette changed).
    pub full: bool,
    grapheme: Vec<u8>,
}

// SAFETY: used by one thread at a time, under the session's lock.
unsafe impl Send for Renderer {}

impl Renderer {
    pub fn new() -> Renderer {
        let (mut state, mut rows, mut cells) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: out-pointers for three handles.
        unsafe {
            assert_eq!(ghostty_render_state_new(std::ptr::null(), &mut state), SUCCESS);
            assert_eq!(ghostty_render_state_row_iterator_new(std::ptr::null(), &mut rows), SUCCESS);
            assert_eq!(ghostty_render_state_row_cells_new(std::ptr::null(), &mut cells), SUCCESS);
        }
        Renderer { state, rows, cells, cache: Vec::new(), columns: 0, full: true, grapheme: vec![0; 64] }
    }

    /// The part that needs the terminal: copies what changed into the
    /// render state (the lock is held only for this).
    pub fn begin(&mut self, vt: &Vt) {
        // SAFETY: live handles; the caller holds the terminal's lock.
        unsafe { ghostty_render_state_begin_update(self.state, vt.raw) };
    }

    fn get<T>(&self, data: std::ffi::c_int, mut value: T) -> T {
        // SAFETY: `T` is the documented output type of `data`.
        unsafe { ghostty_render_state_get(self.state, data, (&mut value as *mut T).cast()) };
        value
    }

    /// The rest, after the terminal's lock is released: the frame.
    pub fn finish(&mut self, modes: Modes, focused: bool) -> Snapshot {
        // SAFETY: completes the update `begin` started.
        unsafe { ghostty_render_state_end_update(self.state) };
        let columns = self.get(RENDER_DATA_COLS, 0u16) as usize;
        let lines = self.get(RENDER_DATA_ROWS, 0u16) as usize;
        let dirty = self.get(RENDER_DATA_DIRTY, RENDER_DIRTY_FULL);
        let colors = self.get(RENDER_DATA_COLORS, GhosttyRenderStateColors::default());
        let cursor = self.get(
            RENDER_DATA_CURSOR,
            GhosttyRenderStateCursor { size: std::mem::size_of::<GhosttyRenderStateCursor>(), ..Default::default() },
        );
        let full = self.full || dirty == RENDER_DIRTY_FULL || columns != self.columns || lines != self.cache.len();
        if full {
            self.cache = vec![Cached::default(); lines];
            self.columns = columns;
        }
        let mut iterator = self.rows;
        // SAFETY: fills the iterator from the render state.
        unsafe {
            ghostty_render_state_get(self.state, RENDER_DATA_ROW_ITERATOR, (&mut iterator as *mut GhosttyRenderStateRowIterator).cast())
        };
        let mut selection = Vec::new();
        let mut y = 0;
        // SAFETY: the iterator walks the state's rows, top to bottom.
        while y < lines && unsafe { ghostty_render_state_row_iterator_next(self.rows) } {
            let mut row_dirty = false;
            unsafe { ghostty_render_state_row_get(self.rows, ROW_DATA_DIRTY, (&mut row_dirty as *mut bool).cast()) };
            if full || dirty != RENDER_DIRTY_FALSE && row_dirty {
                self.cache[y] = self.read_row(&colors, columns);
            }
            let mut range =
                GhosttyRenderStateRowSelection { size: std::mem::size_of::<GhosttyRenderStateRowSelection>(), ..Default::default() };
            if unsafe {
                ghostty_render_state_row_get(self.rows, ROW_DATA_SELECTION, (&mut range as *mut GhosttyRenderStateRowSelection).cast())
            } == SUCCESS
            {
                let end = (range.end_x as usize + 1).min(columns);
                if end > range.start_x as usize {
                    selection.push((y, range.start_x as usize, end));
                }
            }
            y += 1;
        }
        // SAFETY: every row was read; marks the frame consumed.
        unsafe { ghostty_render_state_clean(self.state) };
        self.full = false;
        let cursor = (cursor.visible && cursor.viewport_has_value)
            .then(|| {
                let row = cursor.viewport_y as usize;
                let column = (cursor.viewport_x as usize).saturating_sub(cursor.wide_tail as usize);
                let cached = self.cache.get(row)?;
                Some(Cursor {
                    row,
                    column,
                    kind: match cursor.visual_style {
                        _ if !focused => CursorKind::Hollow,
                        CURSOR_BAR => CursorKind::Beam,
                        CURSOR_UNDERLINE => CursorKind::Underline,
                        CURSOR_BLOCK_HOLLOW => CursorKind::Hollow,
                        _ => CursorKind::Block,
                    },
                    wide: cached.wide.get(column).copied().unwrap_or(false),
                    ch: cached.row.text.chars().nth(column).unwrap_or(' '),
                })
            })
            .flatten();
        let scrollbar = &modes.scrollbar;
        let history = scrollbar.total.saturating_sub(scrollbar.len) as usize;
        Snapshot {
            columns,
            lines,
            rows: self.cache.iter().map(|c| c.row.clone()).collect(),
            selection,
            cursor,
            display_offset: history.saturating_sub(scrollbar.offset as usize),
            history,
            app_cursor: modes.app_cursor,
            bracketed_paste: modes.bracketed_paste,
            mouse_reporting: modes.mouse_reporting,
            sgr_mouse: modes.sgr_mouse,
            alt_screen: modes.alt_screen,
            alternate_scroll: modes.alternate_scroll,
        }
    }

    /// A cell's text: its codepoint, or the whole grapheme cluster.
    fn cell_text(&mut self, raw: GhosttyCell, tag: std::ffi::c_int) -> String {
        if tag == CELL_CONTENT_CODEPOINT_GRAPHEME {
            loop {
                let mut buffer = GhosttyBuffer { ptr: self.grapheme.as_mut_ptr(), cap: self.grapheme.len(), len: 0 };
                // SAFETY: a buffer of `cap` bytes.
                let result = unsafe {
                    ghostty_render_state_row_cells_get(self.cells, CELLS_DATA_GRAPHEMES_UTF8, (&mut buffer as *mut GhosttyBuffer).cast())
                };
                if result == OUT_OF_SPACE && buffer.len > self.grapheme.len() {
                    self.grapheme.resize(buffer.len, 0);
                    continue;
                }
                if result == SUCCESS && buffer.len > 0 {
                    return String::from_utf8_lossy(&self.grapheme[..buffer.len]).into_owned();
                }
                break;
            }
        }
        let mut codepoint = 0u32;
        // SAFETY: a cell value and its documented output type.
        unsafe { ghostty_cell_get(raw, CELL_DATA_CODEPOINT, (&mut codepoint as *mut u32).cast()) };
        char::from_u32(codepoint).filter(|c| *c != '\0').unwrap_or(' ').to_string()
    }

    /// One row's runs and fills, from the cells at the iterator's row.
    fn read_row(&mut self, colors: &GhosttyRenderStateColors, columns: usize) -> Cached {
        let mut cells = self.cells;
        // SAFETY: fills the cells handle for the current row.
        unsafe { ghostty_render_state_row_get(self.rows, ROW_DATA_CELLS, (&mut cells as *mut GhosttyRenderStateRowCells).cast()) };
        let color = |c: GhosttyColorRgb| Rgb { r: c.r, g: c.g, b: c.b };
        let (default_fg, default_bg) = (color(colors.foreground), color(colors.background));
        let mut target = Row::default();
        let mut raw_row: GhosttyRow = 0;
        // SAFETY: the current row's raw value, and its documented output type.
        unsafe {
            if ghostty_render_state_row_get(self.rows, ROW_DATA_RAW, (&mut raw_row as *mut GhosttyRow).cast()) == SUCCESS {
                ghostty_row_get(raw_row, ROW_WRAP, (&mut target.wrapped as *mut bool).cast());
            }
        }
        let mut wide_cells = vec![false; columns];
        let mut column = 0;
        while column < columns && unsafe { ghostty_render_state_row_cells_next(self.cells) } {
            let this = column;
            column += 1;
            let mut raw: GhosttyCell = 0;
            let (mut wide, mut tag, mut styled) = (CELL_WIDE_NARROW, CELL_CONTENT_CODEPOINT, false);
            // SAFETY: the current cell's raw value, decoded by Ghostty.
            unsafe {
                ghostty_render_state_row_cells_get(self.cells, CELLS_DATA_RAW, (&mut raw as *mut GhosttyCell).cast());
                ghostty_cell_get(raw, CELL_DATA_WIDE, (&mut wide as *mut std::ffi::c_int).cast());
                ghostty_cell_get(raw, CELL_DATA_CONTENT_TAG, (&mut tag as *mut std::ffi::c_int).cast());
                ghostty_cell_get(raw, CELL_DATA_HAS_STYLING, (&mut styled as *mut bool).cast());
            }
            if wide == CELL_WIDE_SPACER_TAIL {
                target.text.push(' ');
                continue;
            }
            let mut style = GhosttyStyle::default();
            let (mut fg, mut bg) = (default_fg, default_bg);
            if styled || tag == CELL_CONTENT_BG_COLOR_PALETTE || tag == CELL_CONTENT_BG_COLOR_RGB {
                let mut background = GhosttyColorRgb::default();
                // SAFETY: the current cell's style and resolved background.
                unsafe {
                    ghostty_render_state_row_cells_get(self.cells, CELLS_DATA_STYLE, (&mut style as *mut GhosttyStyle).cast());
                    if ghostty_render_state_row_cells_get(self.cells, CELLS_DATA_BG_COLOR, (&mut background as *mut GhosttyColorRgb).cast())
                        == SUCCESS
                    {
                        bg = color(background);
                    }
                }
                fg = match style.fg_color.tag {
                    // xterm.js's `drawBoldTextInBrightColors`: bold text in
                    // one of the eight normal colours takes its bright twin.
                    // SAFETY: the tag says which arm is set.
                    STYLE_COLOR_PALETTE => {
                        let index = unsafe { style.fg_color.value.palette } as usize;
                        color(colors.palette[if style.bold && index < 8 { index + 8 } else { index }])
                    }
                    STYLE_COLOR_RGB => color(unsafe { style.fg_color.value.rgb }),
                    _ => default_fg,
                };
            }
            if style.inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            if style.invisible {
                fg = bg;
            }
            let cells = if wide == CELL_WIDE_WIDE { 2 } else { 1 };
            if cells == 2 {
                wide_cells[this] = true;
            }
            if bg != default_bg {
                match target.fills.last_mut() {
                    Some(fill) if fill.column + fill.cells == this && fill.color == bg => fill.cells += cells,
                    _ => target.fills.push(Fill { column: this, cells, color: bg }),
                }
            }
            let text = self.cell_text(raw, tag);
            let ch = text.chars().next().unwrap_or(' ');
            target.text.push(ch);
            let (bold, italic, underline, strike, dim) = (style.bold, style.italic, style.underline != 0, style.strikethrough, style.faint);
            let ascii = ch.is_ascii() && cells == 1 && text.len() == 1;
            // Spaces join any run beside them; they draw nothing.
            let blank = ch == ' ' && text.len() == 1 && !underline && !strike;
            match target.runs.last_mut() {
                Some(run)
                    if run.ascii
                        && ascii
                        && run.column + run.cells == this
                        && (blank
                            || (run.color == fg
                                && run.bold == bold
                                && run.italic == italic
                                && run.underline == underline
                                && run.strike == strike
                                && run.dim == dim)) =>
                {
                    run.text.push_str(&text);
                    run.cells += cells;
                }
                _ if blank => {}
                _ => target.runs.push(Run { column: this, cells, text, color: fg, bold, italic, underline, strike, dim, ascii }),
            }
        }
        // Trailing spaces draw nothing.
        for run in target.runs.iter_mut().filter(|run| run.ascii) {
            let trimmed = run.text.trim_end_matches(' ').len();
            run.cells -= run.text.len() - trimmed;
            run.text.truncate(trimmed);
        }
        target.runs.retain(|run| !run.text.is_empty());
        Cached { row: target, wide: wide_cells }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // SAFETY: freed once.
        unsafe {
            ghostty_render_state_row_cells_free(self.cells);
            ghostty_render_state_row_iterator_free(self.rows);
            ghostty_render_state_free(self.state);
        }
    }
}
