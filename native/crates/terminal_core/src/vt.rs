//! One Ghostty terminal (`ghostty_terminal_*`): the screen, scrollback,
//! modes, colours and selection, fed by [`Vt::write`]. Not thread-safe:
//! [`crate::session`] keeps it under a lock. Answers the terminal owes the
//! shell (device reports, colours, sizes) come out of Ghostty's `write_pty`
//! effect and go to the PTY through [`Effects`].

use crate::ffi::*;
use crate::pty::WindowSize;
use crate::render::{Palette, Rgb};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// What Ghostty's effect callbacks reach, shared with the session: they run
/// inside [`Vt::write`], under the terminal's lock, so they only queue.
#[derive(Default)]
pub(crate) struct Effects {
    /// Where answers go: the running shell's PTY writer, with the shell's
    /// generation.
    pub replies: Mutex<Option<(u64, Sender<Vec<u8>>)>>,
    pub size: Mutex<Option<WindowSize>>,
    /// The theme's background is dark (`CSI ? 996 n`).
    pub dark: AtomicBool,
    pub bell: AtomicBool,
    pub title: AtomicBool,
}

unsafe extern "C" fn write_pty(_: GhosttyTerminal, userdata: *mut c_void, data: *const u8, len: usize) {
    // SAFETY: `userdata` is the `Effects` the `Vt` keeps alive; `data` is
    // `len` bytes for this call.
    let (effects, bytes) = unsafe { (&*(userdata as *const Effects), std::slice::from_raw_parts(data, len)) };
    if let Some((_, replies)) = effects.replies.lock().unwrap().as_ref() {
        let _ = replies.send(bytes.to_vec());
    }
}

unsafe extern "C" fn bell(_: GhosttyTerminal, userdata: *mut c_void) {
    // SAFETY: as above.
    unsafe { &*(userdata as *const Effects) }.bell.store(true, Ordering::Release);
}

unsafe extern "C" fn title_changed(_: GhosttyTerminal, userdata: *mut c_void) {
    // SAFETY: as above.
    unsafe { &*(userdata as *const Effects) }.title.store(true, Ordering::Release);
}

unsafe extern "C" fn size(_: GhosttyTerminal, userdata: *mut c_void, out: *mut GhosttySizeReportSize) -> bool {
    // SAFETY: as above; `out` is Ghostty's.
    let effects = unsafe { &*(userdata as *const Effects) };
    let Some(size) = *effects.size.lock().unwrap() else { return false };
    unsafe {
        *out = GhosttySizeReportSize {
            rows: size.lines,
            columns: size.columns,
            cell_width: size.cell_width.into(),
            cell_height: size.cell_height.into(),
        };
    }
    true
}

unsafe extern "C" fn color_scheme(_: GhosttyTerminal, userdata: *mut c_void, out: *mut std::ffi::c_int) -> bool {
    // SAFETY: as above.
    let effects = unsafe { &*(userdata as *const Effects) };
    unsafe {
        *out = if effects.dark.load(Ordering::Acquire) { COLOR_SCHEME_DARK } else { COLOR_SCHEME_LIGHT };
    }
    true
}

fn rgb(color: Rgb) -> GhosttyColorRgb {
    GhosttyColorRgb { r: color.r, g: color.g, b: color.b }
}

/// Bytes Ghostty allocated, copied out and freed.
fn take(ptr: *mut u8, len: usize) -> Vec<u8> {
    if ptr.is_null() {
        return Vec::new();
    }
    // SAFETY: `ptr` is `len` bytes from Ghostty's default allocator.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    unsafe { ghostty_free(std::ptr::null(), ptr, len) };
    bytes
}

pub(crate) struct Vt {
    pub raw: GhosttyTerminal,
    effects: Arc<Effects>,
}

// SAFETY: the terminal is used by one thread at a time, under the
// session's lock.
unsafe impl Send for Vt {}

impl Vt {
    pub fn new(columns: u16, lines: u16, scrollback: usize, effects: Arc<Effects>) -> Vt {
        let mut raw: GhosttyTerminal = std::ptr::null_mut();
        // SAFETY: an out-pointer for the handle.
        let result = unsafe { ghostty_terminal_new(std::ptr::null(), &mut raw, columns.max(1), lines.max(1)) };
        assert!(result == SUCCESS && !raw.is_null(), "ghostty_terminal_new failed ({result})");
        let vt = Vt { raw, effects };
        let userdata = Arc::as_ptr(&vt.effects) as *const c_void;
        // SAFETY: callbacks are `extern "C"` functions of the documented
        // types; the userdata outlives the terminal (the `Vt` holds it).
        unsafe {
            ghostty_terminal_set(raw, OPT_USERDATA, userdata);
            ghostty_terminal_set(raw, OPT_WRITE_PTY, write_pty as WritePtyFn as *const c_void);
            ghostty_terminal_set(raw, OPT_BELL, bell as BellFn as *const c_void);
            ghostty_terminal_set(raw, OPT_TITLE_CHANGED, title_changed as TitleChangedFn as *const c_void);
            ghostty_terminal_set(raw, OPT_SIZE, size as SizeFn as *const c_void);
            ghostty_terminal_set(raw, OPT_COLOR_SCHEME, color_scheme as ColorSchemeFn as *const c_void);
            ghostty_terminal_set(raw, OPT_SCROLLBACK_MAX_LINES, (&scrollback as *const usize).cast());
            // Grapheme clusters (an emoji ZWJ sequence, a letter and its
            // marks) take one cell group, as Ghostty's own default
            // (`grapheme-width-method = unicode`) has them.
            let grapheme = GhosttyTerminalModeConfig { mode: dec_mode(2027), value: true };
            ghostty_terminal_set(raw, OPT_MODE_DEFAULT, (&grapheme as *const GhosttyTerminalModeConfig).cast());
            let terminfo = GhosttyString { ptr: b"xterm-256color".as_ptr(), len: 14 };
            ghostty_terminal_set(raw, OPT_TERMINFO_NAME, (&terminfo as *const GhosttyString).cast());
        }
        vt
    }

    /// Output from the shell.
    pub fn write(&mut self, bytes: &[u8]) {
        // SAFETY: a live terminal and a byte slice.
        unsafe { ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len()) };
    }

    /// Text the app writes into the screen itself (a restored session, a
    /// note): queries in it are answered to no one, as T3 Code's
    /// captured-session restore detaches `write_pty`, so a replayed device
    /// query can't put its reply into the new shell.
    pub fn write_without_replies(&mut self, bytes: &[u8]) {
        // SAFETY: a live terminal; the callback is set back as it was.
        unsafe {
            ghostty_terminal_set(self.raw, OPT_WRITE_PTY, std::ptr::null());
            ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len());
            ghostty_terminal_set(self.raw, OPT_WRITE_PTY, write_pty as WritePtyFn as *const c_void);
        }
        self.effects.bell.store(false, Ordering::Release);
        self.effects.title.store(false, Ordering::Release);
    }

    pub fn resize(&mut self, size: WindowSize) {
        // SAFETY: a live terminal.
        unsafe {
            ghostty_terminal_resize(
                self.raw,
                size.columns.max(1),
                size.lines.max(1),
                size.cell_width.max(1).into(),
                size.cell_height.max(1).into(),
            )
        };
    }

    /// The theme's colours as the terminal's defaults, so OSC 4, 10 and 11
    /// queries answer with them and programs' overrides sit on top.
    pub fn set_palette(&mut self, palette: &Palette) {
        let colors: Vec<GhosttyColorRgb> = (0..=255u8).map(|i| rgb(palette.indexed(i))).collect();
        let (fg, bg, cursor) = (rgb(palette.foreground), rgb(palette.background), rgb(palette.cursor));
        // SAFETY: pointers to colours, and to 256 of them, as documented.
        unsafe {
            ghostty_terminal_set(self.raw, OPT_COLOR_FOREGROUND, (&fg as *const GhosttyColorRgb).cast());
            ghostty_terminal_set(self.raw, OPT_COLOR_BACKGROUND, (&bg as *const GhosttyColorRgb).cast());
            ghostty_terminal_set(self.raw, OPT_COLOR_CURSOR, (&cursor as *const GhosttyColorRgb).cast());
            ghostty_terminal_set(self.raw, OPT_COLOR_PALETTE, colors.as_ptr().cast());
        }
        let luminance = 0.299 * palette.background.r as f32 + 0.587 * palette.background.g as f32 + 0.114 * palette.background.b as f32;
        self.effects.dark.store(luminance < 128., Ordering::Release);
    }

    fn get<T>(&self, data: std::ffi::c_int, mut value: T) -> Option<T> {
        // SAFETY: `T` is the documented output type of `data`.
        (unsafe { ghostty_terminal_get(self.raw, data, (&mut value as *mut T).cast()) } == SUCCESS).then_some(value)
    }

    pub fn mode(&self, mode: u16) -> bool {
        let mut config = GhosttyTerminalModeConfig { mode: dec_mode(mode), value: false };
        // SAFETY: a mode query, as documented.
        let ok = unsafe { ghostty_terminal_get(self.raw, DATA_MODE, (&mut config as *mut GhosttyTerminalModeConfig).cast()) } == SUCCESS;
        ok && config.value
    }

    pub fn alt_screen(&self) -> bool {
        self.get(DATA_ACTIVE_SCREEN, 0 as std::ffi::c_int) == Some(SCREEN_ALTERNATE)
    }

    pub fn mouse_tracking(&self) -> bool {
        self.get(DATA_MOUSE_TRACKING, false).unwrap_or(false)
    }

    pub fn kitty_flags(&self) -> u8 {
        self.get(DATA_KITTY_KEYBOARD_FLAGS, 0u8).unwrap_or(0)
    }

    pub fn scrollbar(&self) -> GhosttyTerminalScrollbar {
        self.get(DATA_SCROLLBAR, GhosttyTerminalScrollbar::default()).unwrap_or_default()
    }

    /// The cursor in the active area: (column, row).
    pub fn cursor(&self) -> (u16, u16) {
        (self.get(DATA_CURSOR_X, 0u16).unwrap_or(0), self.get(DATA_CURSOR_Y, 0u16).unwrap_or(0))
    }

    pub fn size(&self) -> (u16, u16) {
        (self.get(DATA_COLS, 0u16).unwrap_or(0), self.get(DATA_ROWS, 0u16).unwrap_or(0))
    }

    /// The title a program set (OSC 0 and 2).
    pub fn title(&self) -> String {
        let title = self.get(DATA_TITLE, GhosttyString { ptr: std::ptr::null(), len: 0 });
        match title {
            Some(s) if !s.ptr.is_null() && s.len > 0 => {
                // SAFETY: borrowed until the next mutating call; copied now.
                String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(s.ptr, s.len) }).into_owned()
            }
            _ => String::new(),
        }
    }

    /// Takes the effects' bell and title-change flags.
    pub fn take_events(&self) -> (bool, Option<String>) {
        let bell = self.effects.bell.swap(false, Ordering::AcqRel);
        let title = self.effects.title.swap(false, Ordering::AcqRel).then(|| self.title());
        (bell, title)
    }

    pub fn scroll(&mut self, tag: std::ffi::c_int, delta: isize) {
        let behavior = GhosttyTerminalScrollViewport { tag, value: GhosttyTerminalScrollViewportValue { delta } };
        // SAFETY: a live terminal.
        unsafe { ghostty_terminal_scroll_viewport(self.raw, behavior) };
    }

    /// The cell at a point (`tag`: `POINT_VIEWPORT`, `POINT_SCREEN`…).
    pub fn grid_ref(&self, tag: std::ffi::c_int, x: u16, y: u32) -> Option<GhosttyGridRef> {
        let mut out = GhosttyGridRef::default();
        // SAFETY: a point and an out-reference.
        (unsafe { ghostty_terminal_grid_ref(self.raw, GhosttyPoint::new(tag, x, y), &mut out) } == SUCCESS).then_some(out)
    }

    pub fn point(&self, grid_ref: &GhosttyGridRef, tag: std::ffi::c_int) -> Option<(u16, u32)> {
        let mut out = GhosttyPointCoordinate::default();
        // SAFETY: a fresh reference from this terminal.
        (unsafe { ghostty_terminal_point_from_grid_ref(self.raw, grid_ref, tag, &mut out) } == SUCCESS).then_some((out.x, out.y))
    }

    pub fn set_selection(&mut self, selection: Option<&GhosttySelection>) {
        let value = selection.map_or(std::ptr::null(), |s| (s as *const GhosttySelection).cast());
        // SAFETY: a selection of fresh references, or none.
        unsafe { ghostty_terminal_set(self.raw, OPT_SELECTION, value) };
    }

    pub fn selection(&self) -> Option<GhosttySelection> {
        self.get(DATA_SELECTION, GhosttySelection::default())
    }

    pub fn select_word(&self, grid_ref: GhosttyGridRef) -> Option<GhosttySelection> {
        let options = GhosttyTerminalSelectWordOptions {
            size: std::mem::size_of::<GhosttyTerminalSelectWordOptions>(),
            grid_ref,
            boundary_codepoints: std::ptr::null(),
            boundary_codepoints_len: 0,
        };
        let mut out = GhosttySelection::default();
        // SAFETY: options with Ghostty's default word boundaries.
        (unsafe { ghostty_terminal_select_word(self.raw, &options, &mut out) } == SUCCESS).then_some(out)
    }

    pub fn select_line(&self, grid_ref: GhosttyGridRef) -> Option<GhosttySelection> {
        let options = GhosttyTerminalSelectLineOptions {
            size: std::mem::size_of::<GhosttyTerminalSelectLineOptions>(),
            grid_ref,
            whitespace: std::ptr::null(),
            whitespace_len: 0,
            semantic_prompt_boundary: false,
        };
        let mut out = GhosttySelection::default();
        // SAFETY: as above.
        (unsafe { ghostty_terminal_select_line(self.raw, &options, &mut out) } == SUCCESS).then_some(out)
    }

    pub fn select_all(&self) -> Option<GhosttySelection> {
        let mut out = GhosttySelection::default();
        // SAFETY: an out-selection.
        (unsafe { ghostty_terminal_select_all(self.raw, &mut out) } == SUCCESS).then_some(out)
    }

    /// The selection as plain text, wrapped rows joined and trailing blanks
    /// trimmed (Ghostty's copy).
    pub fn selection_text(&self) -> Option<String> {
        let options = GhosttyTerminalSelectionFormatOptions {
            size: std::mem::size_of::<GhosttyTerminalSelectionFormatOptions>(),
            emit: FORMAT_PLAIN,
            unwrap: true,
            trim: true,
            selection: std::ptr::null(),
        };
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0usize);
        // SAFETY: out-pointers for an allocation freed by `take`.
        let result = unsafe { ghostty_terminal_selection_format_alloc(self.raw, std::ptr::null(), options, &mut ptr, &mut len) };
        (result == SUCCESS).then(|| String::from_utf8_lossy(&take(ptr, len)).into_owned())
    }

    /// The active screen and its scrollback, formatted (`FORMAT_PLAIN` or
    /// `FORMAT_VT`), wrapped rows joined.
    pub fn format(&self, emit: std::ffi::c_int) -> String {
        self.format_with(emit, true)
    }

    /// Whether the screen row `y` (`POINT_SCREEN`) starts a shell prompt,
    /// as OSC 133;A marked it.
    pub fn row_is_prompt(&self, y: u32) -> bool {
        let Some(grid_ref) = self.grid_ref(POINT_SCREEN, 0, y) else { return false };
        let mut row: GhosttyRow = 0;
        // SAFETY: a fresh reference from this terminal, and out-values of the
        // types the header names.
        unsafe {
            if ghostty_grid_ref_row(&grid_ref, &mut row) != SUCCESS {
                return false;
            }
            let mut state: std::ffi::c_int = 0;
            ghostty_row_get(row, ROW_SEMANTIC_PROMPT, (&mut state as *mut std::ffi::c_int).cast()) == SUCCESS && state == ROW_PROMPT
        }
    }

    /// [`Vt::format`], with wrapped rows joined or (`unwrap` false) one
    /// line per screen row.
    pub fn format_with(&self, emit: std::ffi::c_int, unwrap: bool) -> String {
        let mut extra = GhosttyFormatterTerminalExtra { size: std::mem::size_of::<GhosttyFormatterTerminalExtra>(), ..Default::default() };
        extra.screen.size = std::mem::size_of::<GhosttyFormatterScreenExtra>();
        let options = GhosttyFormatterTerminalOptions {
            size: std::mem::size_of::<GhosttyFormatterTerminalOptions>(),
            emit,
            unwrap,
            trim: true,
            extra,
            selection: std::ptr::null(),
        };
        let mut formatter: GhosttyFormatter = std::ptr::null_mut();
        // SAFETY: the formatter borrows this terminal only for this call.
        unsafe {
            if ghostty_formatter_terminal_new(std::ptr::null(), &mut formatter, self.raw, options) != SUCCESS {
                return String::new();
            }
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0usize);
            let result = ghostty_formatter_format_alloc(formatter, std::ptr::null(), &mut ptr, &mut len);
            ghostty_formatter_free(formatter);
            if result != SUCCESS {
                return String::new();
            }
            String::from_utf8_lossy(&take(ptr, len)).into_owned()
        }
    }
}

impl Drop for Vt {
    fn drop(&mut self) {
        // SAFETY: freed once; nothing uses it after.
        unsafe { ghostty_terminal_free(self.raw) };
    }
}
