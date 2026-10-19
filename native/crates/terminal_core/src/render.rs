//! What a frame draws (`Snapshot`): the visible rows as runs of one style,
//! background boxes, the selection and the cursor, with colours resolved
//! from the theme and xterm.js's default palette, as the Electron terminal
//! shows them (`src/terminal/TerminalPane.tsx`'s `theme()`).

use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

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
    rgb(0x2e3436), rgb(0xcc0000), rgb(0x4e9a06), rgb(0xc4a000), rgb(0x3465a4), rgb(0x75507b), rgb(0x06989a), rgb(0xd3d7cf),
    rgb(0x555753), rgb(0xef2929), rgb(0x8ae234), rgb(0xfce94f), rgb(0x729fcf), rgb(0xad7fa8), rgb(0x34e2e2), rgb(0xeeeeec),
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

/// A cell colour in the palette, with the terminal's own overrides (OSC 4,
/// 10, 11) first.
fn resolve<T>(term: &Term<T>, palette: &Palette, color: Color) -> Rgb {
    let colors = term.colors();
    match color {
        Color::Spec(rgb) => rgb,
        Color::Indexed(index) => colors[index as usize].unwrap_or_else(|| palette.indexed(index)),
        Color::Named(named) => colors[named].unwrap_or_else(|| match named {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground => palette.foreground,
            NamedColor::Background => palette.background,
            NamedColor::Cursor => palette.cursor,
            other => {
                let index = other as usize;
                if index < 16 {
                    palette.ansi[index]
                } else {
                    // Dim black…white.
                    palette.ansi[(index - NamedColor::DimBlack as usize).min(7)]
                }
            }
        }),
    }
}

/// xterm.js's `drawBoldTextInBrightColors`: bold text in one of the eight
/// normal colours takes its bright twin.
fn brighten(color: Color) -> Color {
    match color {
        Color::Named(named) if (named as usize) < 8 => Color::Indexed(named as u8 + 8),
        Color::Indexed(index) if index < 8 => Color::Indexed(index + 8),
        other => other,
    }
}

/// The frame's content, read under the terminal's lock.
pub fn snapshot<T: alacritty_terminal::event::EventListener>(term: &Term<T>, palette: &Palette, focused: bool) -> Snapshot {
    let content = term.renderable_content();
    let (columns, lines) = (term.columns(), term.screen_lines());
    let offset = content.display_offset;
    let mut rows: Vec<Row> = vec![Row::default(); lines];
    for indexed in content.display_iter {
        let row = (indexed.point.line.0 + offset as i32) as usize;
        if row >= lines {
            continue;
        }
        let cell = indexed.cell;
        let target = &mut rows[row];
        let column = indexed.point.column.0;
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            target.text.push(' ');
            continue;
        }
        let (mut fg, mut bg) = (cell.fg, cell.bg);
        if cell.flags.contains(Flags::BOLD) {
            fg = brighten(fg);
        }
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        let mut color = resolve(term, palette, fg);
        let background = resolve(term, palette, bg);
        if cell.flags.contains(Flags::HIDDEN) {
            color = background;
        }
        let cells = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        if background != palette.background {
            match target.fills.last_mut() {
                Some(fill) if fill.column + fill.cells == column && fill.color == background => fill.cells += cells,
                _ => target.fills.push(Fill { column, cells, color: background }),
            }
        }
        let ch = if cell.c == '\0' { ' ' } else { cell.c };
        target.text.push(ch);
        let bold = cell.flags.contains(Flags::BOLD);
        let italic = cell.flags.contains(Flags::ITALIC);
        let underline = cell.flags.intersects(Flags::ALL_UNDERLINES);
        let strike = cell.flags.contains(Flags::STRIKEOUT);
        let dim = cell.flags.contains(Flags::DIM);
        let mut text = String::new();
        text.push(ch);
        let zerowidth = cell.zerowidth().is_some_and(|marks| !marks.is_empty());
        if let Some(marks) = cell.zerowidth() {
            text.extend(marks);
        }
        let ascii = ch.is_ascii() && cells == 1 && !zerowidth;
        // Spaces join any run beside them; they draw nothing.
        let blank = ch == ' ' && !underline && !strike;
        match target.runs.last_mut() {
            Some(run)
                if run.ascii
                    && ascii
                    && run.column + run.cells == column
                    && (blank || (run.color == color && run.bold == bold && run.italic == italic && run.underline == underline && run.strike == strike && run.dim == dim)) =>
            {
                run.text.push_str(&text);
                run.cells += cells;
            }
            _ if blank => {}
            _ => target.runs.push(Run { column, cells, text, color, bold, italic, underline, strike, dim, ascii }),
        }
    }
    for row in &mut rows {
        // Trailing spaces draw nothing.
        for run in row.runs.iter_mut().filter(|run| run.ascii) {
            let trimmed = run.text.trim_end_matches(' ').len();
            run.cells -= run.text.len() - trimmed;
            run.text.truncate(trimmed);
        }
        row.runs.retain(|run| !run.text.is_empty());
    }
    let mut selection = Vec::new();
    if let Some(range) = content.selection {
        let first = (range.start.line.0 + offset as i32).max(0);
        let last = (range.end.line.0 + offset as i32).min(lines as i32 - 1);
        for row in first..=last {
            let line = row - offset as i32;
            let start = if range.is_block || line == range.start.line.0 { range.start.column.0 } else { 0 };
            let end = if range.is_block || line == range.end.line.0 { range.end.column.0 + 1 } else { columns };
            if row >= 0 && end > start {
                selection.push((row as usize, start, end.min(columns)));
            }
        }
    }
    let cursor = match content.cursor.shape {
        CursorShape::Hidden => None,
        shape => {
            let point = content.cursor.point;
            let row = point.line.0 + offset as i32;
            (row >= 0 && (row as usize) < lines).then(|| {
                let cell = &term.grid()[Point::new(Line(point.line.0), Column(point.column.0))];
                Cursor {
                    row: row as usize,
                    column: point.column.0,
                    kind: match shape {
                        _ if !focused => CursorKind::Hollow,
                        CursorShape::Underline => CursorKind::Underline,
                        CursorShape::Beam => CursorKind::Beam,
                        CursorShape::HollowBlock => CursorKind::Hollow,
                        _ => CursorKind::Block,
                    },
                    wide: cell.flags.contains(Flags::WIDE_CHAR),
                    ch: if cell.c == '\0' { ' ' } else { cell.c },
                }
            })
        }
    };
    let mode = content.mode;
    Snapshot {
        columns,
        lines,
        rows,
        selection,
        cursor,
        display_offset: offset,
        history: term.grid().history_size(),
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        mouse_reporting: mode.intersects(TermMode::MOUSE_MODE),
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
    }
}
