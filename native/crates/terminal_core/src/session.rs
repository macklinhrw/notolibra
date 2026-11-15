//! One terminal: a shell in a pseudo-terminal ([`crate::pty`]), parsed by
//! Ghostty's libghostty-vt ([`crate::vt`]) on a reader thread
//! (`electron/terminal-service.ts`'s session, with node-pty and the
//! headless xterm). The screen and its scrollback live in Ghostty's
//! terminal; a frame reads them through Ghostty's render state, holding the
//! terminal's lock only to copy what changed ([`Terminal::snapshot`]), so
//! output at any rate never waits for drawing and drawing never waits for
//! more than a lock.

use crate::ffi::{FORMAT_PLAIN, GhosttySelection, POINT_SCREEN, POINT_VIEWPORT, SCROLL_BOTTOM, SCROLL_DELTA, SCROLL_TOP};
use crate::input::{Key, KeyEncoder, Mouse, MouseEncoder};
use crate::pty::{self, WindowSize};
use crate::render::{Modes, Palette, Renderer, Rgb, Snapshot};
use crate::vt::{Effects, Vt};
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the terminal tells its view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    /// New output to draw.
    Wakeup,
    Title(String),
    Bell,
    /// The shell exited, with its code when it had one.
    Exited(Option<i32>),
}

#[derive(Clone, Debug)]
pub struct SpawnOptions {
    pub shell: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Variables set in the shell's environment.
    pub env: Vec<(String, String)>,
    /// Variables removed from it (the app's own).
    pub unset: Vec<String>,
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
    /// Lines kept above the screen (the Electron terminal's 5000).
    pub scrollback: usize,
    /// Written into the screen before the shell starts: the last session's
    /// lines ([`Terminal::history`]).
    pub replay: Vec<u8>,
}

/// How a selection grows from where it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionKind {
    /// Character by character (a drag).
    Simple,
    /// By word (a double click).
    Word,
    /// By line (a triple click).
    Lines,
}

/// A cell in screen coordinates (scrollback included), so a selection
/// keeps its place while the view scrolls.
type ScreenPoint = (u16, u32);

/// The selection being made: where it started, how it grows, and for words
/// and lines the unit it started on (T3 Code's `beginSelection` and
/// `extendSelectionTo`).
struct Gesture {
    anchor: ScreenPoint,
    right: bool,
    kind: SelectionKind,
    base: Option<(ScreenPoint, ScreenPoint)>,
}

/// The terminal and what reads and writes it, under one lock.
struct Inner {
    vt: Vt,
    keys: KeyEncoder,
    mouse: MouseEncoder,
    gesture: Option<Gesture>,
}

/// The running shell.
struct Shell {
    /// Bytes to the shell, written in order by its writer thread.
    input: Sender<Vec<u8>>,
    main: File,
    stop: Arc<AtomicBool>,
}

/// A terminal and the shell running in it.
pub struct Terminal {
    inner: Arc<Mutex<Inner>>,
    renderer: Mutex<Renderer>,
    effects: Arc<Effects>,
    on_event: Arc<dyn Fn(TerminalEvent) + Send + Sync>,
    options: SpawnOptions,
    palette: Mutex<Palette>,
    size: Mutex<WindowSize>,
    shell: Mutex<Option<Shell>>,
    pid: Mutex<Option<i32>>,
    exited: Arc<Mutex<Option<Option<i32>>>>,
    /// Counts the shells started, so answers go only to the running one.
    generation: AtomicU64,
    /// Bytes of output read from the shells, so far ([`Terminal::received`]).
    received: Arc<AtomicU64>,
}

impl Terminal {
    /// Starts the shell. `on_event` is called on the reader thread: it
    /// should only queue the event.
    pub fn spawn(options: SpawnOptions, on_event: Arc<dyn Fn(TerminalEvent) + Send + Sync>) -> std::io::Result<Terminal> {
        let size = WindowSize {
            columns: options.columns.max(2),
            lines: options.lines.max(1),
            cell_width: options.cell_width.max(1),
            cell_height: options.cell_height.max(1),
        };
        let effects = Arc::new(Effects::default());
        *effects.size.lock().unwrap() = Some(size);
        let mut vt = Vt::new(size.columns, size.lines, options.scrollback, effects.clone());
        vt.resize(size);
        let palette = Palette {
            foreground: Rgb { r: 0xda, g: 0xda, b: 0xda },
            background: Rgb { r: 0x0a, g: 0x0b, b: 0x11 },
            cursor: Rgb { r: 0x7d, g: 0xcf, b: 0xff },
            cursor_text: Rgb { r: 0x0a, g: 0x0b, b: 0x11 },
            ansi: crate::render::XTERM_ANSI,
        };
        vt.set_palette(&palette);
        let terminal = Terminal {
            inner: Arc::new(Mutex::new(Inner { vt, keys: KeyEncoder::new(), mouse: MouseEncoder::new(), gesture: None })),
            renderer: Mutex::new(Renderer::new()),
            effects,
            on_event,
            options,
            palette: Mutex::new(palette),
            size: Mutex::new(size),
            shell: Mutex::new(None),
            pid: Mutex::new(None),
            exited: Arc::default(),
            generation: AtomicU64::new(0),
            received: Arc::default(),
        };
        if !terminal.options.replay.is_empty() {
            terminal.inject(&terminal.options.replay);
        }
        terminal.start_shell()?;
        Ok(terminal)
    }

    fn start_shell(&self) -> std::io::Result<()> {
        let options = &self.options;
        let cwd = if options.cwd.is_dir() {
            options.cwd.clone()
        } else {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
        };
        let size = *self.size.lock().unwrap();
        let (main, mut child) = pty::spawn(&pty::Spawn {
            program: &options.shell,
            args: &options.args,
            cwd: &cwd,
            env: &options.env,
            unset: &options.unset,
            size,
        })?;
        let pid = child.id() as i32;
        *self.pid.lock().unwrap() = Some(pid);
        *self.exited.lock().unwrap() = None;

        // Input and Ghostty's answers, in order, on a thread of their own,
        // so a shell that isn't reading never blocks the reader.
        let (input, queue) = mpsc::channel::<Vec<u8>>();
        let mut writer = main.try_clone()?;
        std::thread::Builder::new().name("terminal-writer".into()).spawn(move || {
            for bytes in queue {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        })?;
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        *self.effects.replies.lock().unwrap() = Some((generation, input.clone()));

        // Output into the terminal until the PTY closes or the terminal ends.
        let stop = Arc::new(AtomicBool::new(false));
        let (done, drained) = mpsc::channel::<()>();
        {
            let (inner, on_event, stop, mut reader, received) =
                (self.inner.clone(), self.on_event.clone(), stop.clone(), main.try_clone()?, self.received.clone());
            std::thread::Builder::new().name("terminal-reader".into()).spawn(move || {
                let mut buffer = vec![0u8; 1 << 16];
                while !stop.load(Ordering::Acquire) {
                    if !pty::readable(&reader, 100) {
                        continue;
                    }
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => {
                            received.fetch_add(n as u64, Ordering::AcqRel);
                            let (bell, title) = {
                                let mut inner = inner.lock().unwrap();
                                inner.vt.write(&buffer[..n]);
                                inner.vt.take_events()
                            };
                            if let Some(title) = title {
                                on_event(TerminalEvent::Title(title));
                            }
                            if bell {
                                on_event(TerminalEvent::Bell);
                            }
                            on_event(TerminalEvent::Wakeup);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        // EIO: the shell's side has closed.
                        Err(_) => break,
                    }
                }
                let _ = done.send(());
            })?;
        }

        // The shell's exit, once its last output is read.
        {
            let (effects, exited, on_event, stop) = (self.effects.clone(), self.exited.clone(), self.on_event.clone(), stop.clone());
            std::thread::Builder::new().name("terminal-wait".into()).spawn(move || {
                let code = child.wait().ok().and_then(|status| status.code());
                let _ = drained.recv_timeout(Duration::from_millis(250));
                {
                    let mut replies = effects.replies.lock().unwrap();
                    if replies.as_ref().is_some_and(|(current, _)| *current == generation) {
                        *replies = None;
                    }
                }
                *exited.lock().unwrap() = Some(code);
                // A terminal that was shut down has no one to tell.
                if !stop.load(Ordering::Acquire) {
                    on_event(TerminalEvent::Exited(code));
                }
            })?;
        }
        *self.shell.lock().unwrap() = Some(Shell { input, main, stop });
        Ok(())
    }

    /// The shell's process id, while it runs.
    pub fn pid(&self) -> Option<i32> {
        if self.exited().is_some() { None } else { *self.pid.lock().unwrap() }
    }

    /// `Some(code)` once the shell has exited.
    pub fn exited(&self) -> Option<Option<i32>> {
        *self.exited.lock().unwrap()
    }

    /// Bytes of output read so far: unchanged while the terminal is quiet.
    pub fn received(&self) -> u64 {
        self.received.load(Ordering::Acquire)
    }

    /// The program the shell is running in the foreground, when it isn't
    /// at its prompt: (its process group, the group leader's name). Read as
    /// Terminal.app and Alacritty do, with `tcgetpgrp` on the PTY: a shell
    /// with job control puts each command in a process group of its own
    /// and gives it the terminal, then takes the terminal back at its
    /// prompt. `None` while the shell itself has the terminal (at its
    /// prompt, or running a builtin) and once it has exited.
    pub fn foreground(&self) -> Option<(i32, String)> {
        use std::os::fd::AsRawFd as _;
        let shell = self.pid()?;
        let group = {
            let running = self.shell.lock().unwrap();
            // SAFETY: the descriptor is open while the lock holds the shell.
            unsafe { libc::tcgetpgrp(running.as_ref()?.main.as_raw_fd()) }
        };
        if group <= 0 || group == shell {
            return None;
        }
        Some((group, process_name(group).unwrap_or_default()))
    }

    /// Whether a full-screen program (an editor, `less`, `htop`) has the
    /// alternate screen, which [`Terminal::text`] then reads.
    pub fn alt_screen(&self) -> bool {
        self.inner.lock().unwrap().vt.alt_screen()
    }

    /// A new shell below the old screen, after the last one exited.
    pub fn restart(&self) -> std::io::Result<()> {
        if self.exited().is_none() {
            return Ok(());
        }
        if let Some(shell) = self.shell.lock().unwrap().take() {
            shell.stop.store(true, Ordering::Release);
        }
        self.inject(b"\r\n");
        self.start_shell()
    }

    /// Sends bytes to the shell (typing, pastes, mouse reports) and scrolls
    /// to the bottom, as xterm.js does on input.
    pub fn write(&self, bytes: Vec<u8>) {
        self.scroll_to_bottom();
        if let Some(shell) = self.shell.lock().unwrap().as_ref() {
            let _ = shell.input.send(bytes);
        }
    }

    /// Writes text into the screen itself, as if the shell had printed it;
    /// queries in it get no answer ([`Vt::write_without_replies`]).
    pub fn inject(&self, bytes: &[u8]) {
        self.inner.lock().unwrap().vt.write_without_replies(bytes);
        (self.on_event)(TerminalEvent::Wakeup);
    }

    pub fn set_palette(&self, palette: Palette) {
        {
            let mut current = self.palette.lock().unwrap();
            if *current == palette {
                return;
            }
            *current = palette;
        }
        self.inner.lock().unwrap().vt.set_palette(&palette);
        self.renderer.lock().unwrap().full = true;
    }

    pub fn size(&self) -> (usize, usize) {
        let size = *self.size.lock().unwrap();
        (size.columns as usize, size.lines as usize)
    }

    /// Fits the screen and the shell to a new size (columns, lines, and the
    /// cell's pixel size for programs that ask).
    pub fn resize(&self, columns: u16, lines: u16, cell_width: u16, cell_height: u16) {
        let size =
            WindowSize { columns: columns.max(2), lines: lines.max(1), cell_width: cell_width.max(1), cell_height: cell_height.max(1) };
        {
            let mut current = self.size.lock().unwrap();
            if current.columns == size.columns && current.lines == size.lines {
                return;
            }
            *current = size;
        }
        *self.effects.size.lock().unwrap() = Some(size);
        self.inner.lock().unwrap().vt.resize(size);
        if let Some(shell) = self.shell.lock().unwrap().as_ref() {
            pty::resize(&shell.main, size);
        }
    }

    /// What a frame draws.
    pub fn snapshot(&self, focused: bool) -> Snapshot {
        let mut renderer = self.renderer.lock().unwrap();
        let modes = {
            let inner = self.inner.lock().unwrap();
            renderer.begin(&inner.vt);
            Modes::read(&inner.vt)
        };
        renderer.finish(modes, focused)
    }

    /// The scrollback's rows: how many the screen has, the first one in view
    /// and how many are in view (screen rows, `POINT_SCREEN`).
    pub fn scroll_position(&self) -> (u64, u64, u64) {
        let bar = self.inner.lock().unwrap().vt.scrollbar();
        (bar.total, bar.offset, bar.len)
    }

    /// Shows screen row `row` at the top of the view, as near as the
    /// scrollback allows.
    pub fn scroll_to_row(&self, row: u64) {
        let mut inner = self.inner.lock().unwrap();
        inner.vt.scroll(SCROLL_TOP, 0);
        inner.vt.scroll(SCROLL_DELTA, row as isize);
    }

    /// The cursor as a screen point: (column, screen row).
    pub fn cursor_on_screen(&self) -> (u16, u64) {
        let inner = self.inner.lock().unwrap();
        let (column, row) = inner.vt.cursor();
        let (_, lines) = inner.vt.size();
        let total = inner.vt.scrollbar().total;
        (column, total.saturating_sub(lines as u64) + row as u64)
    }

    /// The screen rows that start a shell prompt (OSC 133;A), top first:
    /// what `[[` and `]]` jump between. Empty when the shell marks none.
    pub fn prompt_rows(&self) -> Vec<u64> {
        let inner = self.inner.lock().unwrap();
        let total = inner.vt.scrollbar().total;
        (0..total).filter(|&y| inner.vt.row_is_prompt(y as u32)).collect()
    }

    /// The scrollback and screen as plain text, one line per screen row
    /// (wrapped rows apart), for terminal-normal's `/`.
    pub fn row_text(&self) -> Vec<String> {
        self.inner.lock().unwrap().vt.format_with(FORMAT_PLAIN, false).split('\n').map(|line| line.trim_end().to_owned()).collect()
    }

    /// Selects from one screen point to the other, inclusive, whichever
    /// comes first; whole rows with `lines` (terminal-normal's `v` and `V`).
    pub fn select_between(&self, from: (u16, u64), to: (u16, u64), lines: bool) {
        let mut inner = self.inner.lock().unwrap();
        let (mut a, mut b) = (from, to);
        if (b.1, b.0) < (a.1, a.0) {
            std::mem::swap(&mut a, &mut b);
        }
        if lines {
            let (columns, _) = inner.vt.size();
            a.0 = 0;
            b.0 = columns.saturating_sub(1);
        }
        let selection = Self::selection(&inner.vt, (a.0, a.1 as u32), (b.0, b.1 as u32));
        inner.vt.set_selection(selection.as_ref());
        inner.gesture = None;
    }

    /// Scrolls the view by `lines` (up is positive), within the scrollback.
    pub fn scroll(&self, lines: i32) {
        self.inner.lock().unwrap().vt.scroll(SCROLL_DELTA, -(lines as isize));
    }

    pub fn scroll_to_bottom(&self) {
        let mut inner = self.inner.lock().unwrap();
        let bar = inner.vt.scrollbar();
        if bar.offset + bar.len < bar.total {
            inner.vt.scroll(SCROLL_BOTTOM, 0);
        }
    }

    /// The screen point of a visible cell.
    fn screen_point(vt: &Vt, row: usize, column: usize) -> Option<ScreenPoint> {
        let (columns, lines) = vt.size();
        let (column, row) = ((column as u16).min(columns.saturating_sub(1)), (row as u32).min(lines.saturating_sub(1) as u32));
        vt.point(&vt.grid_ref(POINT_VIEWPORT, column, row)?, POINT_SCREEN)
    }

    /// A selection snapshot over two screen points, inclusive.
    fn selection(vt: &Vt, start: ScreenPoint, end: ScreenPoint) -> Option<GhosttySelection> {
        Some(GhosttySelection {
            start: vt.grid_ref(POINT_SCREEN, start.0, start.1)?,
            end: vt.grid_ref(POINT_SCREEN, end.0, end.1)?,
            ..GhosttySelection::default()
        })
    }

    /// A selection's two ends, in screen order.
    fn bounds(vt: &Vt, selection: &GhosttySelection) -> Option<(ScreenPoint, ScreenPoint)> {
        let (a, b) = (vt.point(&selection.start, POINT_SCREEN)?, vt.point(&selection.end, POINT_SCREEN)?);
        Some(if (a.1, a.0) <= (b.1, b.0) { (a, b) } else { (b, a) })
    }

    /// The word or line at a screen point, as its bounds.
    fn unit(vt: &Vt, kind: SelectionKind, at: ScreenPoint) -> Option<(ScreenPoint, ScreenPoint)> {
        let grid_ref = vt.grid_ref(POINT_SCREEN, at.0, at.1)?;
        let selection = match kind {
            SelectionKind::Word => vt.select_word(grid_ref)?,
            SelectionKind::Lines => vt.select_line(grid_ref)?,
            SelectionKind::Simple => return None,
        };
        Self::bounds(vt, &selection)
    }

    /// Starts a selection at a visible cell; `right` is the cell's right half.
    pub fn select_start(&self, row: usize, column: usize, right: bool, kind: SelectionKind) {
        let mut inner = self.inner.lock().unwrap();
        let Some(anchor) = Self::screen_point(&inner.vt, row, column) else { return };
        let base = Self::unit(&inner.vt, kind, anchor);
        let selection = base.and_then(|(start, end)| Self::selection(&inner.vt, start, end));
        inner.vt.set_selection(selection.as_ref());
        // A click on a blank grows by character, as a drag does.
        let kind = if base.is_some() { kind } else { SelectionKind::Simple };
        inner.gesture = Some(Gesture { anchor, right, kind, base });
    }

    /// Moves the selection's end to a visible cell.
    pub fn select_to(&self, row: usize, column: usize, right: bool) {
        let mut inner = self.inner.lock().unwrap();
        let Some(point) = Self::screen_point(&inner.vt, row, column) else { return };
        if inner.gesture.is_none() {
            // ⇧-click after a selection that wasn't dragged (select all):
            // grow it from its start.
            let Some(start) = inner.vt.selection().and_then(|s| Self::bounds(&inner.vt, &s)).map(|(start, _)| start) else { return };
            inner.gesture = Some(Gesture { anchor: start, right: false, kind: SelectionKind::Simple, base: None });
        }
        let gesture = inner.gesture.as_ref().unwrap();
        let (columns, _) = inner.vt.size();
        let range = match gesture.base {
            // Words and lines: from the unit it started on to the one under
            // the pointer, whichever way.
            Some(base) => {
                let unit = Self::unit(&inner.vt, gesture.kind, point).unwrap_or((point, point));
                if (point.1, point.0) < (base.0.1, base.0.0) { Some((unit.0, base.1)) } else { Some((base.0, unit.1)) }
            }
            // Characters: a cell is in once the pointer passes its middle.
            None => {
                let (mut from, mut to) = ((gesture.anchor, gesture.right), (point, right));
                if (to.0.1, to.0.0, to.1) < (from.0.1, from.0.0, from.1) {
                    std::mem::swap(&mut from, &mut to);
                }
                let next = |(x, y): ScreenPoint| if x + 1 < columns { (x + 1, y) } else { (0, y + 1) };
                let first = if from.1 { next(from.0) } else { from.0 };
                let last = if to.1 {
                    Some(to.0)
                } else if to.0.0 > 0 {
                    Some((to.0.0 - 1, to.0.1))
                } else {
                    to.0.1.checked_sub(1).map(|y| (columns.saturating_sub(1), y))
                };
                last.filter(|last| (first.1, first.0) <= (last.1, last.0)).map(|last| (first, last))
            }
        };
        let selection = range.and_then(|(start, end)| Self::selection(&inner.vt, start, end));
        inner.vt.set_selection(selection.as_ref());
    }

    pub fn select_all(&self) {
        let mut inner = self.inner.lock().unwrap();
        let selection = inner.vt.select_all();
        inner.vt.set_selection(selection.as_ref());
        inner.gesture = None;
    }

    pub fn clear_selection(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.vt.set_selection(None);
        inner.gesture = None;
    }

    /// The selected text, wrapped lines joined; `None` with nothing selected.
    pub fn selection_text(&self) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner.vt.selection()?;
        inner.vt.selection_text().filter(|text| !text.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.inner.lock().unwrap().vt.selection().is_some()
    }

    /// ⌘K, as xterm.js's `clear()`: the line with the cursor becomes the
    /// first, and everything above it and the scrollback go.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        let (column, row) = inner.vt.cursor();
        let mut bytes = String::new();
        if row > 0 {
            // Scroll the lines above it off, keep the cursor's column.
            bytes.push_str(&format!("\x1b[{row}S\x1b[1;{}H", column + 1));
        }
        // Then the scrollback (ED 3).
        bytes.push_str("\x1b[3J");
        inner.vt.write_without_replies(bytes.as_bytes());
        inner.vt.scroll(SCROLL_BOTTOM, 0);
        inner.vt.set_selection(None);
        inner.gesture = None;
        drop(inner);
        (self.on_event)(TerminalEvent::Wakeup);
    }

    /// The scrollback and screen as bytes a new terminal replays
    /// ([`crate::history`]). A full-screen program's screen (an editor,
    /// `less`) isn't history: `None` while one runs, unless the terminal is
    /// `ending`, when it is put away for the shell's screen below it.
    pub fn history(&self, ending: bool) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        if inner.vt.alt_screen() {
            if !ending {
                return None;
            }
            // Back to the primary screen, however the program left it.
            for leave in [&b"\x1b[?1049l"[..], b"\x1b[?1047l", b"\x1b[?47l"] {
                if !inner.vt.alt_screen() {
                    break;
                }
                inner.vt.write_without_replies(leave);
            }
        }
        Some(crate::history::serialize(&inner.vt))
    }

    /// The shell's working directory, while it runs (macOS: the process's
    /// current directory, as Terminal.app and VS Code read it without the
    /// shell's help).
    pub fn cwd(&self) -> Option<PathBuf> {
        let pid = self.pid()?;
        working_directory(pid)
    }

    /// The scrollback and screen as plain text (`screenText`): wrapped rows
    /// joined, trailing blank lines dropped.
    pub fn text(&self) -> Vec<String> {
        let text = self.inner.lock().unwrap().vt.format(FORMAT_PLAIN);
        let mut lines: Vec<String> = text.split('\n').map(|line| line.trim_end().to_owned()).collect();
        while lines.last().is_some_and(|line| line.trim().is_empty()) {
            lines.pop();
        }
        lines
    }

    /// The bytes for a key in the terminal's current modes (Ghostty's key
    /// encoder: legacy xterm keys, application cursor keys, or the Kitty
    /// keyboard protocol when a program enables it), or `None` when the
    /// terminal doesn't take it.
    pub fn key_bytes(&self, key: &Key) -> Option<Vec<u8>> {
        let mut inner = self.inner.lock().unwrap();
        let (raw, flags) = (inner.vt.raw, inner.vt.kitty_flags());
        inner.keys.encode(raw, flags, key)
    }

    /// The mouse report for a program that reads the mouse, in the mode and
    /// format it asked for; `None` when it wants none of this.
    pub fn mouse_bytes(&self, mouse: &Mouse) -> Option<Vec<u8>> {
        let size = *self.size.lock().unwrap();
        let mut inner = self.inner.lock().unwrap();
        let raw = inner.vt.raw;
        inner.mouse.encode(raw, (size.columns, size.lines, size.cell_width, size.cell_height), mouse)
    }

    /// A paste as the shell should get it, bracketed when it asked
    /// ([`crate::input::paste_bytes`]).
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        let bracketed = self.inner.lock().unwrap().vt.mode(2004);
        crate::input::paste_bytes(text, bracketed)
    }

    /// Ends the shell this terminal started (SIGHUP, as closing a terminal
    /// does; SIGKILL a second later if it is still there) and nothing else.
    pub fn shutdown(&self) {
        if let Some(shell) = self.shell.lock().unwrap().take() {
            shell.stop.store(true, Ordering::Release);
        }
        *self.effects.replies.lock().unwrap() = None;
        if let Some(pid) = self.pid.lock().unwrap().take()
            && self.exited().is_none()
        {
            std::thread::spawn(move || {
                // SAFETY: signals only the shell this terminal started.
                unsafe {
                    libc::kill(pid, libc::SIGHUP);
                }
                std::thread::sleep(Duration::from_secs(1));
                unsafe {
                    if libc::kill(pid, 0) == 0 {
                        libc::kill(pid, libc::SIGKILL);
                    }
                }
            });
        }
    }
}

#[cfg(target_os = "macos")]
fn working_directory(pid: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: the buffer is a `proc_vnodepathinfo` of the size passed.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, info.as_mut_ptr().cast(), size) };
    if read != size {
        return None;
    }
    // SAFETY: filled by the call above.
    let info = unsafe { info.assume_init() };
    let path: &[libc::c_char] = info.pvi_cdir.vip_path.as_flattened();
    let bytes: Vec<u8> = path.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)))
}

/// A process's name (`proc_name`).
#[cfg(target_os = "macos")]
fn process_name(pid: i32) -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is writable for the length passed.
    let length = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (length > 0).then(|| String::from_utf8_lossy(&buffer[..length as usize]).into_owned())
}

#[cfg(target_os = "linux")]
fn process_name(pid: i32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|name| name.trim().to_owned())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_name(_: i32) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn working_directory(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn working_directory(_: i32) -> Option<PathBuf> {
    None
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shutdown();
    }
}
