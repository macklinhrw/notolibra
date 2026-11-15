//! Hand-written bindings to the parts of libghostty-vt's C API the terminal
//! uses (`vendor/libghostty-vt/include/ghostty/vt/*.h`, Ghostty
//! `15ff186f`). The API is marked unstable, so these bind exactly the
//! vendored revision; `tests::bindings_match_the_vendored_library` checks the
//! struct sizes against the library's own type manifest
//! (`ghostty_type_json`). Enums are C `int`s; sized structs carry their
//! `size` first.

#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_void};

pub type GhosttyResult = c_int;
pub const SUCCESS: GhosttyResult = 0;
pub const INVALID_VALUE: GhosttyResult = -2;
pub const OUT_OF_SPACE: GhosttyResult = -3;
pub const NO_VALUE: GhosttyResult = -4;

#[repr(C)]
pub struct GhosttyTerminalImpl {
    _private: [u8; 0],
}
pub type GhosttyTerminal = *mut GhosttyTerminalImpl;
#[repr(C)]
pub struct GhosttyRenderStateImpl {
    _private: [u8; 0],
}
pub type GhosttyRenderState = *mut GhosttyRenderStateImpl;
#[repr(C)]
pub struct GhosttyRowIteratorImpl {
    _private: [u8; 0],
}
pub type GhosttyRenderStateRowIterator = *mut GhosttyRowIteratorImpl;
#[repr(C)]
pub struct GhosttyRowCellsImpl {
    _private: [u8; 0],
}
pub type GhosttyRenderStateRowCells = *mut GhosttyRowCellsImpl;
#[repr(C)]
pub struct GhosttyFormatterImpl {
    _private: [u8; 0],
}
pub type GhosttyFormatter = *mut GhosttyFormatterImpl;
#[repr(C)]
pub struct GhosttyKeyEncoderImpl {
    _private: [u8; 0],
}
pub type GhosttyKeyEncoder = *mut GhosttyKeyEncoderImpl;
#[repr(C)]
pub struct GhosttyKeyEventImpl {
    _private: [u8; 0],
}
pub type GhosttyKeyEvent = *mut GhosttyKeyEventImpl;
#[repr(C)]
pub struct GhosttyMouseEncoderImpl {
    _private: [u8; 0],
}
pub type GhosttyMouseEncoder = *mut GhosttyMouseEncoderImpl;
#[repr(C)]
pub struct GhosttyMouseEventImpl {
    _private: [u8; 0],
}
pub type GhosttyMouseEvent = *mut GhosttyMouseEventImpl;

pub type GhosttyCell = u64;
pub type GhosttyRow = u64;
pub type GhosttyMods = u16;
pub type GhosttyMode = u16;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyString {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
pub struct GhosttyBuffer {
    pub ptr: *mut u8,
    pub cap: usize,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GhosttyColorRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

// --- types.h, io.h -------------------------------------------------------

pub const FORMAT_PLAIN: c_int = 0;
pub const FORMAT_VT: c_int = 1;

pub type GhosttyWriterFn = unsafe extern "C" fn(userdata: *mut c_void, data: *const u8, len: usize) -> bool;

#[repr(C)]
pub struct GhosttyWriter {
    pub write: GhosttyWriterFn,
    pub userdata: *mut c_void,
}

// --- point.h, grid_ref.h, selection.h --------------------------------------

pub const POINT_ACTIVE: c_int = 0;
pub const POINT_VIEWPORT: c_int = 1;
pub const POINT_SCREEN: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GhosttyPointCoordinate {
    pub x: u16,
    pub y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union GhosttyPointValue {
    pub coordinate: GhosttyPointCoordinate,
    pub _padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyPoint {
    pub tag: c_int,
    pub value: GhosttyPointValue,
}

impl GhosttyPoint {
    pub fn new(tag: c_int, x: u16, y: u32) -> GhosttyPoint {
        GhosttyPoint { tag, value: GhosttyPointValue { _padding: [0; 2] } }.with(x, y)
    }

    fn with(mut self, x: u16, y: u32) -> GhosttyPoint {
        self.value.coordinate = GhosttyPointCoordinate { x, y };
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyGridRef {
    pub size: usize,
    pub node: *mut c_void,
    pub x: u16,
    pub y: u16,
}

impl Default for GhosttyGridRef {
    fn default() -> GhosttyGridRef {
        GhosttyGridRef { size: std::mem::size_of::<GhosttyGridRef>(), node: std::ptr::null_mut(), x: 0, y: 0 }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttySelection {
    pub size: usize,
    pub start: GhosttyGridRef,
    pub end: GhosttyGridRef,
    pub rectangle: bool,
}

impl Default for GhosttySelection {
    fn default() -> GhosttySelection {
        GhosttySelection {
            size: std::mem::size_of::<GhosttySelection>(),
            start: GhosttyGridRef::default(),
            end: GhosttyGridRef::default(),
            rectangle: false,
        }
    }
}

#[repr(C)]
pub struct GhosttyTerminalSelectWordOptions {
    pub size: usize,
    pub grid_ref: GhosttyGridRef,
    pub boundary_codepoints: *const u32,
    pub boundary_codepoints_len: usize,
}

#[repr(C)]
pub struct GhosttyTerminalSelectLineOptions {
    pub size: usize,
    pub grid_ref: GhosttyGridRef,
    pub whitespace: *const u32,
    pub whitespace_len: usize,
    pub semantic_prompt_boundary: bool,
}

#[repr(C)]
pub struct GhosttyTerminalSelectionFormatOptions {
    pub size: usize,
    pub emit: c_int,
    pub unwrap: bool,
    pub trim: bool,
    pub selection: *const GhosttySelection,
}

// --- color.h, style.h, screen.h --------------------------------------------

pub const STYLE_COLOR_NONE: c_int = 0;
pub const STYLE_COLOR_PALETTE: c_int = 1;
pub const STYLE_COLOR_RGB: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub union GhosttyStyleColorValue {
    pub palette: u8,
    pub rgb: GhosttyColorRgb,
    pub _padding: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyStyleColor {
    pub tag: c_int,
    pub value: GhosttyStyleColorValue,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyStyle {
    pub size: usize,
    pub fg_color: GhosttyStyleColor,
    pub bg_color: GhosttyStyleColor,
    pub underline_color: GhosttyStyleColor,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub overline: bool,
    pub underline: c_int,
}

impl Default for GhosttyStyle {
    fn default() -> GhosttyStyle {
        let none = GhosttyStyleColor { tag: STYLE_COLOR_NONE, value: GhosttyStyleColorValue { _padding: 0 } };
        GhosttyStyle {
            size: std::mem::size_of::<GhosttyStyle>(),
            fg_color: none,
            bg_color: none,
            underline_color: none,
            bold: false,
            italic: false,
            faint: false,
            blink: false,
            inverse: false,
            invisible: false,
            strikethrough: false,
            overline: false,
            underline: 0,
        }
    }
}

pub const CELL_CONTENT_CODEPOINT: c_int = 0;
pub const CELL_CONTENT_CODEPOINT_GRAPHEME: c_int = 1;
pub const CELL_CONTENT_BG_COLOR_PALETTE: c_int = 2;
pub const CELL_CONTENT_BG_COLOR_RGB: c_int = 3;

pub const CELL_WIDE_NARROW: c_int = 0;
pub const CELL_WIDE_WIDE: c_int = 1;
pub const CELL_WIDE_SPACER_TAIL: c_int = 2;
pub const CELL_WIDE_SPACER_HEAD: c_int = 3;

pub const CELL_DATA_CODEPOINT: c_int = 1;
pub const CELL_DATA_CONTENT_TAG: c_int = 2;
pub const CELL_DATA_WIDE: c_int = 3;
pub const CELL_DATA_HAS_STYLING: c_int = 5;

// --- render.h ----------------------------------------------------------------

pub const RENDER_DIRTY_FALSE: c_int = 0;
pub const RENDER_DIRTY_PARTIAL: c_int = 1;
pub const RENDER_DIRTY_FULL: c_int = 2;

pub const CURSOR_BAR: c_int = 0;
pub const CURSOR_BLOCK: c_int = 1;
pub const CURSOR_UNDERLINE: c_int = 2;
pub const CURSOR_BLOCK_HOLLOW: c_int = 3;

pub const RENDER_DATA_COLS: c_int = 1;
pub const RENDER_DATA_ROWS: c_int = 2;
pub const RENDER_DATA_DIRTY: c_int = 3;
pub const RENDER_DATA_ROW_ITERATOR: c_int = 4;
pub const RENDER_DATA_CURSOR: c_int = 18;
pub const RENDER_DATA_COLORS: c_int = 19;

pub const ROW_DATA_DIRTY: c_int = 1;
pub const ROW_DATA_RAW: c_int = 2;
pub const ROW_DATA_CELLS: c_int = 3;
pub const ROW_DATA_SELECTION: c_int = 4;
/// `GHOSTTY_ROW_DATA_WRAP` (`ghostty_row_get`): the row soft-wraps into the next.
pub const ROW_WRAP: c_int = 1;
/// `GHOSTTY_ROW_DATA_SEMANTIC_PROMPT` (`ghostty_row_get`): the row's OSC 133
/// prompt state, a `GhosttyRowSemanticPrompt`.
pub const ROW_SEMANTIC_PROMPT: c_int = 6;
/// `GHOSTTY_ROW_SEMANTIC_PROMPT`: a primary prompt line (OSC 133;A).
pub const ROW_PROMPT: c_int = 1;

pub const CELLS_DATA_RAW: c_int = 1;
pub const CELLS_DATA_STYLE: c_int = 2;
pub const CELLS_DATA_BG_COLOR: c_int = 5;
pub const CELLS_DATA_FG_COLOR: c_int = 6;
pub const CELLS_DATA_GRAPHEMES_UTF8: c_int = 9;

#[repr(C)]
#[derive(Default)]
pub struct GhosttyRenderStateRowSelection {
    pub size: usize,
    pub start_x: u16,
    pub end_x: u16,
}

#[repr(C)]
#[derive(Default)]
pub struct GhosttyRenderStateCursor {
    pub size: usize,
    pub viewport_has_value: bool,
    pub viewport_x: u16,
    pub viewport_y: u16,
    pub wide_tail: bool,
    pub visible: bool,
    pub blinking: bool,
    pub password_input: bool,
    pub visual_style: c_int,
}

#[repr(C)]
pub struct GhosttyRenderStateColors {
    pub size: usize,
    pub background: GhosttyColorRgb,
    pub foreground: GhosttyColorRgb,
    pub cursor: GhosttyColorRgb,
    pub cursor_has_value: bool,
    pub palette: [GhosttyColorRgb; 256],
}

impl Default for GhosttyRenderStateColors {
    fn default() -> GhosttyRenderStateColors {
        GhosttyRenderStateColors {
            size: std::mem::size_of::<GhosttyRenderStateColors>(),
            background: GhosttyColorRgb::default(),
            foreground: GhosttyColorRgb::default(),
            cursor: GhosttyColorRgb::default(),
            cursor_has_value: false,
            palette: [GhosttyColorRgb::default(); 256],
        }
    }
}

// --- terminal.h --------------------------------------------------------------

pub const OPT_USERDATA: c_int = 0;
pub const OPT_WRITE_PTY: c_int = 1;
pub const OPT_BELL: c_int = 2;
pub const OPT_TITLE_CHANGED: c_int = 5;
pub const OPT_SIZE: c_int = 6;
pub const OPT_COLOR_SCHEME: c_int = 7;
pub const OPT_COLOR_FOREGROUND: c_int = 11;
pub const OPT_COLOR_BACKGROUND: c_int = 12;
pub const OPT_COLOR_CURSOR: c_int = 13;
pub const OPT_COLOR_PALETTE: c_int = 14;
pub const OPT_SELECTION: c_int = 21;
pub const OPT_SCROLLBACK_MAX_LINES: c_int = 28;
pub const OPT_MODE_DEFAULT: c_int = 33;
pub const OPT_TERMINFO_NAME: c_int = 37;

pub const DATA_COLS: c_int = 1;
pub const DATA_ROWS: c_int = 2;
pub const DATA_CURSOR_X: c_int = 3;
pub const DATA_CURSOR_Y: c_int = 4;
pub const DATA_ACTIVE_SCREEN: c_int = 6;
pub const DATA_KITTY_KEYBOARD_FLAGS: c_int = 8;
pub const DATA_SCROLLBAR: c_int = 9;
pub const DATA_MOUSE_TRACKING: c_int = 11;
pub const DATA_TITLE: c_int = 12;
pub const DATA_SCROLLBACK_ROWS: c_int = 15;
pub const DATA_SELECTION: c_int = 31;
pub const DATA_MODE: c_int = 37;

pub const SCREEN_ALTERNATE: c_int = 1;

pub const SCROLL_TOP: c_int = 0;
pub const SCROLL_BOTTOM: c_int = 1;
pub const SCROLL_DELTA: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub union GhosttyTerminalScrollViewportValue {
    pub delta: isize,
    pub row: usize,
    pub _padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyTerminalScrollViewport {
    pub tag: c_int,
    pub value: GhosttyTerminalScrollViewportValue,
}

#[repr(C)]
#[derive(Default, Debug)]
pub struct GhosttyTerminalScrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

#[repr(C)]
pub struct GhosttyTerminalModeConfig {
    pub mode: GhosttyMode,
    pub value: bool,
}

#[repr(C)]
pub struct GhosttySizeReportSize {
    pub rows: u16,
    pub columns: u16,
    pub cell_width: u32,
    pub cell_height: u32,
}

pub const COLOR_SCHEME_LIGHT: c_int = 0;
pub const COLOR_SCHEME_DARK: c_int = 1;

pub type WritePtyFn = unsafe extern "C" fn(terminal: GhosttyTerminal, userdata: *mut c_void, data: *const u8, len: usize);
pub type BellFn = unsafe extern "C" fn(terminal: GhosttyTerminal, userdata: *mut c_void);
pub type TitleChangedFn = unsafe extern "C" fn(terminal: GhosttyTerminal, userdata: *mut c_void);
pub type SizeFn = unsafe extern "C" fn(terminal: GhosttyTerminal, userdata: *mut c_void, out: *mut GhosttySizeReportSize) -> bool;
pub type ColorSchemeFn = unsafe extern "C" fn(terminal: GhosttyTerminal, userdata: *mut c_void, out: *mut c_int) -> bool;

/// The DEC private mode with this number (`ghostty_mode_new(value, false)`).
pub const fn dec_mode(value: u16) -> GhosttyMode {
    value & 0x7fff
}

// --- formatter.h -------------------------------------------------------------

#[repr(C)]
#[derive(Default)]
pub struct GhosttyFormatterScreenExtra {
    pub size: usize,
    pub cursor: bool,
    pub style: bool,
    pub hyperlink: bool,
    pub protection: bool,
    pub kitty_keyboard: bool,
    pub charsets: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct GhosttyFormatterTerminalExtra {
    pub size: usize,
    pub palette: bool,
    pub modes: bool,
    pub scrolling_region: bool,
    pub tabstops: bool,
    pub pwd: bool,
    pub keyboard: bool,
    pub screen: GhosttyFormatterScreenExtra,
}

#[repr(C)]
pub struct GhosttyFormatterTerminalOptions {
    pub size: usize,
    pub emit: c_int,
    pub unwrap: bool,
    pub trim: bool,
    pub extra: GhosttyFormatterTerminalExtra,
    pub selection: *const GhosttySelection,
}

// --- key/, mouse/ ------------------------------------------------------------

pub const KEY_ACTION_RELEASE: c_int = 0;
pub const KEY_ACTION_PRESS: c_int = 1;
pub const KEY_ACTION_REPEAT: c_int = 2;

pub const MODS_SHIFT: GhosttyMods = 1 << 0;
pub const MODS_CTRL: GhosttyMods = 1 << 1;
pub const MODS_ALT: GhosttyMods = 1 << 2;
pub const MODS_SUPER: GhosttyMods = 1 << 3;

pub const KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT: c_int = 6;
pub const OPTION_AS_ALT_FALSE: c_int = 0;

pub const MOUSE_ACTION_PRESS: c_int = 0;
pub const MOUSE_ACTION_RELEASE: c_int = 1;
pub const MOUSE_ACTION_MOTION: c_int = 2;

pub const MOUSE_BUTTON_LEFT: c_int = 1;
pub const MOUSE_BUTTON_RIGHT: c_int = 2;
pub const MOUSE_BUTTON_MIDDLE: c_int = 3;
pub const MOUSE_BUTTON_FOUR: c_int = 4;
pub const MOUSE_BUTTON_FIVE: c_int = 5;

pub const MOUSE_ENCODER_OPT_SIZE: c_int = 2;
pub const MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: c_int = 3;
pub const MOUSE_ENCODER_OPT_TRACK_LAST_CELL: c_int = 4;

#[repr(C)]
pub struct GhosttyMouseEncoderSize {
    pub size: usize,
    pub screen_width: u32,
    pub screen_height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub padding_top: u32,
    pub padding_bottom: u32,
    pub padding_right: u32,
    pub padding_left: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyMousePosition {
    pub x: f32,
    pub y: f32,
}

pub const BUILD_INFO_VERSION_STRING: c_int = 5;

unsafe extern "C" {
    pub fn ghostty_build_info(data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_type_json() -> *const c_char;
    pub fn ghostty_free(allocator: *const c_void, ptr: *mut u8, len: usize);

    pub fn ghostty_terminal_new(allocator: *const c_void, terminal: *mut GhosttyTerminal, cols: u16, rows: u16) -> GhosttyResult;
    pub fn ghostty_terminal_free(terminal: GhosttyTerminal);
    pub fn ghostty_terminal_resize(
        terminal: GhosttyTerminal,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_set(terminal: GhosttyTerminal, option: c_int, value: *const c_void) -> GhosttyResult;
    pub fn ghostty_terminal_get(terminal: GhosttyTerminal, data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_terminal_vt_write(terminal: GhosttyTerminal, data: *const u8, len: usize);
    pub fn ghostty_terminal_scroll_viewport(terminal: GhosttyTerminal, behavior: GhosttyTerminalScrollViewport);
    pub fn ghostty_terminal_grid_ref(terminal: GhosttyTerminal, point: GhosttyPoint, out_ref: *mut GhosttyGridRef) -> GhosttyResult;
    pub fn ghostty_terminal_point_from_grid_ref(
        terminal: GhosttyTerminal,
        grid_ref: *const GhosttyGridRef,
        tag: c_int,
        out: *mut GhosttyPointCoordinate,
    ) -> GhosttyResult;

    pub fn ghostty_terminal_select_word(
        terminal: GhosttyTerminal,
        options: *const GhosttyTerminalSelectWordOptions,
        out: *mut GhosttySelection,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_select_line(
        terminal: GhosttyTerminal,
        options: *const GhosttyTerminalSelectLineOptions,
        out: *mut GhosttySelection,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_select_all(terminal: GhosttyTerminal, out: *mut GhosttySelection) -> GhosttyResult;
    pub fn ghostty_terminal_selection_format_alloc(
        terminal: GhosttyTerminal,
        allocator: *const c_void,
        options: GhosttyTerminalSelectionFormatOptions,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> GhosttyResult;

    pub fn ghostty_cell_get(cell: GhosttyCell, data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_row_get(row: GhosttyRow, data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_grid_ref_row(grid_ref: *const GhosttyGridRef, out_row: *mut GhosttyRow) -> GhosttyResult;

    pub fn ghostty_render_state_new(allocator: *const c_void, state: *mut GhosttyRenderState) -> GhosttyResult;
    pub fn ghostty_render_state_free(state: GhosttyRenderState);
    pub fn ghostty_render_state_begin_update(state: GhosttyRenderState, terminal: GhosttyTerminal) -> GhosttyResult;
    pub fn ghostty_render_state_end_update(state: GhosttyRenderState) -> GhosttyResult;
    pub fn ghostty_render_state_clean(state: GhosttyRenderState) -> GhosttyResult;
    pub fn ghostty_render_state_get(state: GhosttyRenderState, data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_render_state_row_iterator_new(allocator: *const c_void, out: *mut GhosttyRenderStateRowIterator) -> GhosttyResult;
    pub fn ghostty_render_state_row_iterator_free(iterator: GhosttyRenderStateRowIterator);
    pub fn ghostty_render_state_row_iterator_next(iterator: GhosttyRenderStateRowIterator) -> bool;
    pub fn ghostty_render_state_row_get(iterator: GhosttyRenderStateRowIterator, data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_render_state_row_cells_new(allocator: *const c_void, out: *mut GhosttyRenderStateRowCells) -> GhosttyResult;
    pub fn ghostty_render_state_row_cells_free(cells: GhosttyRenderStateRowCells);
    pub fn ghostty_render_state_row_cells_next(cells: GhosttyRenderStateRowCells) -> bool;
    pub fn ghostty_render_state_row_cells_get(cells: GhosttyRenderStateRowCells, data: c_int, out: *mut c_void) -> GhosttyResult;

    pub fn ghostty_formatter_terminal_new(
        allocator: *const c_void,
        formatter: *mut GhosttyFormatter,
        terminal: GhosttyTerminal,
        options: GhosttyFormatterTerminalOptions,
    ) -> GhosttyResult;
    pub fn ghostty_formatter_format_alloc(
        formatter: GhosttyFormatter,
        allocator: *const c_void,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_formatter_free(formatter: GhosttyFormatter);

    pub fn ghostty_key_encoder_new(allocator: *const c_void, encoder: *mut GhosttyKeyEncoder) -> GhosttyResult;
    pub fn ghostty_key_encoder_free(encoder: GhosttyKeyEncoder);
    pub fn ghostty_key_encoder_setopt(encoder: GhosttyKeyEncoder, option: c_int, value: *const c_void);
    pub fn ghostty_key_encoder_setopt_from_terminal(encoder: GhosttyKeyEncoder, terminal: GhosttyTerminal);
    pub fn ghostty_key_encoder_encode(
        encoder: GhosttyKeyEncoder,
        event: GhosttyKeyEvent,
        out_buf: *mut c_char,
        out_buf_size: usize,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_key_event_new(allocator: *const c_void, event: *mut GhosttyKeyEvent) -> GhosttyResult;
    pub fn ghostty_key_event_free(event: GhosttyKeyEvent);
    pub fn ghostty_key_event_set_action(event: GhosttyKeyEvent, action: c_int);
    pub fn ghostty_key_event_set_key(event: GhosttyKeyEvent, key: c_int);
    pub fn ghostty_key_event_set_mods(event: GhosttyKeyEvent, mods: GhosttyMods);
    pub fn ghostty_key_event_set_consumed_mods(event: GhosttyKeyEvent, mods: GhosttyMods);
    pub fn ghostty_key_event_set_composing(event: GhosttyKeyEvent, composing: bool);
    pub fn ghostty_key_event_set_utf8(event: GhosttyKeyEvent, utf8: *const c_char, len: usize);
    pub fn ghostty_key_event_set_unshifted_codepoint(event: GhosttyKeyEvent, codepoint: u32);

    pub fn ghostty_mouse_encoder_new(allocator: *const c_void, encoder: *mut GhosttyMouseEncoder) -> GhosttyResult;
    pub fn ghostty_mouse_encoder_free(encoder: GhosttyMouseEncoder);
    pub fn ghostty_mouse_encoder_setopt(encoder: GhosttyMouseEncoder, option: c_int, value: *const c_void);
    pub fn ghostty_mouse_encoder_setopt_from_terminal(encoder: GhosttyMouseEncoder, terminal: GhosttyTerminal);
    pub fn ghostty_mouse_encoder_encode(
        encoder: GhosttyMouseEncoder,
        event: GhosttyMouseEvent,
        out_buf: *mut c_char,
        out_buf_size: usize,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_mouse_event_new(allocator: *const c_void, event: *mut GhosttyMouseEvent) -> GhosttyResult;
    pub fn ghostty_mouse_event_free(event: GhosttyMouseEvent);
    pub fn ghostty_mouse_event_set_action(event: GhosttyMouseEvent, action: c_int);
    pub fn ghostty_mouse_event_set_button(event: GhosttyMouseEvent, button: c_int);
    pub fn ghostty_mouse_event_clear_button(event: GhosttyMouseEvent);
    pub fn ghostty_mouse_event_set_mods(event: GhosttyMouseEvent, mods: GhosttyMods);
    pub fn ghostty_mouse_event_set_position(event: GhosttyMouseEvent, position: GhosttyMousePosition);

    pub fn ghostty_paste_encode(
        data: *mut c_char,
        data_len: usize,
        bracketed: bool,
        buf: *mut c_char,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GhosttyResult;
}
