//! One terminal: a shell in a pseudo-terminal, parsed by alacritty_terminal's
//! emulator on its own reader thread (`electron/terminal-service.ts`'s
//! session, with node-pty and the headless xterm). The screen and its
//! scrollback live in the emulator; a frame reads them under its lock
//! ([`Terminal::snapshot`]), so output at any rate never waits for drawing
//! and drawing never waits for more than a lock.

use crate::render::{Palette, Snapshot, snapshot};
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{self, Handler as _};
use std::collections::HashMap;
use std::path::PathBuf;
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

struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

/// The emulator's events, passed on to the view; answers it owes the
/// shell (device reports, colours, sizes) go straight back to the PTY.
#[derive(Clone)]
struct Listener {
    on_event: Arc<dyn Fn(TerminalEvent) + Send + Sync>,
    sender: Arc<Mutex<Option<EventLoopSender>>>,
    palette: Arc<Mutex<Palette>>,
    size: Arc<Mutex<WindowSize>>,
    exited: Arc<Mutex<Option<Option<i32>>>>,
}

impl Listener {
    fn reply(&self, text: String) {
        if let Some(sender) = self.sender.lock().unwrap().as_ref() {
            let _ = sender.send(Msg::Input(text.into_bytes().into()));
        }
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup | Event::CursorBlinkingChange | Event::MouseCursorDirty => (self.on_event)(TerminalEvent::Wakeup),
            Event::Title(title) => (self.on_event)(TerminalEvent::Title(title)),
            Event::ResetTitle => (self.on_event)(TerminalEvent::Title(String::new())),
            Event::Bell => (self.on_event)(TerminalEvent::Bell),
            Event::PtyWrite(text) => self.reply(text),
            Event::ColorRequest(index, format) => {
                let palette = *self.palette.lock().unwrap();
                let color = match index {
                    0..=255 => palette.indexed(index as u8),
                    257 => palette.background,
                    258 => palette.cursor,
                    _ => palette.foreground,
                };
                self.reply(format(color));
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *self.size.lock().unwrap();
                self.reply(format(size));
            }
            Event::ChildExit(status) => {
                *self.exited.lock().unwrap() = Some(status.code());
            }
            Event::Exit => {
                let code = {
                    let mut exited = self.exited.lock().unwrap();
                    *exited.get_or_insert(None)
                };
                (self.on_event)(TerminalEvent::Exited(code));
            }
            // OSC 52 clipboard requests aren't honoured: the app writes the
            // clipboard only for ⌘C.
            Event::ClipboardStore(..) | Event::ClipboardLoad(..) => {}
        }
    }
}

/// A terminal and the shell running in it.
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    options: SpawnOptions,
    pid: Mutex<Option<i32>>,
}

impl Terminal {
    /// Starts the shell. `on_event` is called on the reader thread: it
    /// should only queue the event.
    pub fn spawn(options: SpawnOptions, on_event: Arc<dyn Fn(TerminalEvent) + Send + Sync>) -> std::io::Result<Terminal> {
        let size = WindowSize { num_lines: options.lines.max(1), num_cols: options.columns.max(2), cell_width: options.cell_width.max(1), cell_height: options.cell_height.max(1) };
        let listener = Listener {
            on_event,
            sender: Arc::default(),
            palette: Arc::new(Mutex::new(Palette {
                foreground: ansi::Rgb { r: 0xda, g: 0xda, b: 0xda },
                background: ansi::Rgb { r: 0x0a, g: 0x0b, b: 0x11 },
                cursor: ansi::Rgb { r: 0x7d, g: 0xcf, b: 0xff },
                cursor_text: ansi::Rgb { r: 0x0a, g: 0x0b, b: 0x11 },
                ansi: crate::render::XTERM_ANSI,
            })),
            size: Arc::new(Mutex::new(size)),
            exited: Arc::default(),
        };
        let config = Config { scrolling_history: options.scrollback, ..Config::default() };
        let dimensions = Size { columns: size.num_cols as usize, lines: size.num_lines as usize };
        let term = Arc::new(FairMutex::new(Term::new(config, &dimensions, listener.clone())));
        let terminal = Terminal { term, listener, options, pid: Mutex::new(None) };
        terminal.start_shell()?;
        Ok(terminal)
    }

    fn start_shell(&self) -> std::io::Result<()> {
        let options = &self.options;
        // `env -u` takes the app's variables out; alacritty's spawn only adds.
        let mut args: Vec<String> = Vec::new();
        for name in options.unset.iter().chain(["ALACRITTY_WINDOW_ID".to_owned(), "WINDOWID".to_owned()].iter()) {
            args.push("-u".into());
            args.push(name.clone());
        }
        args.push(options.shell.to_string_lossy().into_owned());
        args.extend(options.args.iter().cloned());
        let cwd = if options.cwd.is_dir() { options.cwd.clone() } else { std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()) };
        let pty_options = tty::Options {
            shell: Some(tty::Shell::new("/usr/bin/env".into(), args)),
            working_directory: Some(cwd),
            drain_on_exit: true,
            env: options.env.iter().cloned().collect::<HashMap<_, _>>(),
        };
        let size = *self.listener.size.lock().unwrap();
        let pty = tty::new(&pty_options, size, 0)?;
        *self.pid.lock().unwrap() = Some(pty.child().id() as i32);
        *self.listener.exited.lock().unwrap() = None;
        let event_loop = EventLoop::new(self.term.clone(), self.listener.clone(), pty, true, false)?;
        *self.listener.sender.lock().unwrap() = Some(event_loop.channel());
        event_loop.spawn();
        Ok(())
    }

    /// The shell's process id, while it runs.
    pub fn pid(&self) -> Option<i32> {
        if self.exited().is_some() { None } else { *self.pid.lock().unwrap() }
    }

    /// `Some(code)` once the shell has exited.
    pub fn exited(&self) -> Option<Option<i32>> {
        *self.listener.exited.lock().unwrap()
    }

    /// A new shell below the old screen, after the last one exited.
    pub fn restart(&self) -> std::io::Result<()> {
        if self.exited().is_none() {
            return Ok(());
        }
        self.inject(b"\r\n");
        self.start_shell()
    }

    /// Sends bytes to the shell (typing, pastes, mouse reports) and scrolls
    /// to the bottom, as xterm.js does on input.
    pub fn write(&self, bytes: Vec<u8>) {
        self.scroll_to_bottom();
        if let Some(sender) = self.listener.sender.lock().unwrap().as_ref() {
            let _ = sender.send(Msg::Input(bytes.into()));
        }
    }

    /// Writes text into the screen itself, as if the shell had printed it.
    pub fn inject(&self, bytes: &[u8]) {
        let mut term = self.term.lock();
        let mut parser: ansi::Processor = ansi::Processor::new();
        parser.advance(&mut *term, bytes);
        drop(term);
        (self.listener.on_event)(TerminalEvent::Wakeup);
    }

    pub fn set_palette(&self, palette: Palette) {
        *self.listener.palette.lock().unwrap() = palette;
    }

    pub fn size(&self) -> (usize, usize) {
        let size = *self.listener.size.lock().unwrap();
        (size.num_cols as usize, size.num_lines as usize)
    }

    /// Fits the screen and the shell to a new size (columns, lines, and the
    /// cell's pixel size for programs that ask).
    pub fn resize(&self, columns: u16, lines: u16, cell_width: u16, cell_height: u16) {
        let size = WindowSize { num_lines: lines.max(1), num_cols: columns.max(2), cell_width: cell_width.max(1), cell_height: cell_height.max(1) };
        {
            let mut current = self.listener.size.lock().unwrap();
            if current.num_cols == size.num_cols && current.num_lines == size.num_lines {
                return;
            }
            *current = size;
        }
        self.term.lock().resize(Size { columns: size.num_cols as usize, lines: size.num_lines as usize });
        if let Some(sender) = self.listener.sender.lock().unwrap().as_ref() {
            let _ = sender.send(Msg::Resize(size));
        }
    }

    /// What a frame draws.
    pub fn snapshot(&self, focused: bool) -> Snapshot {
        let palette = *self.listener.palette.lock().unwrap();
        let term = self.term.lock();
        snapshot(&term, &palette, focused)
    }

    /// Scrolls the view by `lines` (up is positive), within the scrollback.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    pub fn scroll_to_bottom(&self) {
        let mut term = self.term.lock();
        if term.grid().display_offset() != 0 {
            term.scroll_display(Scroll::Bottom);
        }
    }

    fn point(term: &Term<Listener>, row: usize, column: usize) -> Point {
        let offset = term.grid().display_offset() as i32;
        let row = (row as i32).min(term.screen_lines() as i32 - 1);
        Point::new(Line(row - offset), Column(column.min(term.columns() - 1)))
    }

    /// Starts a selection at a visible cell; `right` is the cell's right half.
    pub fn select_start(&self, row: usize, column: usize, right: bool, kind: SelectionKind) {
        let mut term = self.term.lock();
        let point = Self::point(&term, row, column);
        let ty = match kind {
            SelectionKind::Simple => SelectionType::Simple,
            SelectionKind::Word => SelectionType::Semantic,
            SelectionKind::Lines => SelectionType::Lines,
        };
        term.selection = Some(Selection::new(ty, point, if right { Side::Right } else { Side::Left }));
    }

    /// Moves the selection's end to a visible cell.
    pub fn select_to(&self, row: usize, column: usize, right: bool) {
        let mut term = self.term.lock();
        let point = Self::point(&term, row, column);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, if right { Side::Right } else { Side::Left });
        }
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let top = Point::new(Line(-(term.grid().history_size() as i32)), Column(0));
        let bottom = Point::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
        let mut selection = Selection::new(SelectionType::Simple, top, Side::Left);
        selection.update(bottom, Side::Right);
        term.selection = Some(selection);
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    /// The selected text, wrapped lines joined; `None` with nothing selected.
    pub fn selection_text(&self) -> Option<String> {
        let term = self.term.lock();
        term.selection.as_ref().filter(|s| !s.is_empty())?;
        term.selection_to_string().filter(|text| !text.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.term.lock().selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// ⌘K, as xterm.js's `clear()`: the line with the cursor becomes the
    /// first, and everything above it and the scrollback go.
    pub fn clear(&self) {
        let mut term = self.term.lock();
        let cursor = term.grid().cursor.point;
        let line = cursor.line.0.max(0) as usize;
        if line > 0 {
            term.scroll_up(line);
            term.goto(0, cursor.column.0);
        }
        term.clear_screen(ansi::ClearMode::Saved);
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        (self.listener.on_event)(TerminalEvent::Wakeup);
    }

    /// The scrollback and screen as plain text (`screenText`): wrapped rows
    /// joined, trailing blank lines dropped.
    pub fn text(&self) -> Vec<String> {
        let term = self.term.lock();
        let top = Point::new(Line(-(term.grid().history_size() as i32)), Column(0));
        let bottom = Point::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
        let text = term.bounds_to_string(top, bottom);
        let mut lines: Vec<String> = text.split('\n').map(|line| line.trim_end().to_owned()).collect();
        while lines.last().is_some_and(|line| line.trim().is_empty()) {
            lines.pop();
        }
        lines
    }

    /// Ends the shell this terminal started (SIGHUP, as closing a terminal
    /// does; SIGKILL a second later if it is still there) and nothing else.
    pub fn shutdown(&self) {
        if let Some(sender) = self.listener.sender.lock().unwrap().take() {
            let _ = sender.send(Msg::Shutdown);
        }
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

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shutdown();
    }
}
