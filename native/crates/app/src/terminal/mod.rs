//! The Terminal applet (docs/terminal.md; `src/terminal/TerminalPane.tsx`,
//! `terminal.css`): the login shell in the vault folder, through
//! `terminal_core` (a PTY and alacritty_terminal's emulator), drawn with
//! gpui in the theme's note colours, as the Electron terminal draws xterm.js:
//! Menlo 13 px (what xterm.js falls back to from SF Mono) at 1.2 line height, 5,000 lines of scrollback, a blinking
//! block cursor, selection (drag, double and triple click) with ⌘C, ⌘V and
//! paste, ⌘K to clear, web links, resizing to the pane, and the shell's
//! exit, after which any key starts a new one. Closing the tab ends the
//! shell this pane started and nothing else.
//!
//! Output is parsed off the UI thread; a frame reads the visible rows under
//! the emulator's lock and draws them ([`element`]), and new output asks
//! for at most one frame however fast it arrives.

#[cfg(target_os = "macos")]
pub mod check;
mod element;

use crate::code::service;
use futures::StreamExt as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use terminal_core::{Palette, Rgb, SelectionKind, SpawnOptions, Terminal, TerminalEvent};

pub const CONTEXT: &str = "TerminalPane";

actions!(terminal_pane, [CopySelection, PasteText, Clear]);

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([KeyBinding::new("cmd-c", CopySelection, c), KeyBinding::new("cmd-v", PasteText, c), KeyBinding::new("cmd-k", Clear, c)]);
}

/// What a terminal asks of the workspace.
pub enum TerminalPaneEvent {
    /// A web link in the output was clicked.
    OpenUrl(String),
    /// "New terminal" in the context menu: another tab beside this one.
    NewTerminal,
}

impl EventEmitter<TerminalPaneEvent> for TerminalPane {}

/// The variables a shell shouldn't inherit from this app (Electron's
/// `shellEnvironment`, with the native app's own).
pub fn unset_variables() -> Vec<String> {
    std::env::vars()
        .map(|(key, _)| key)
        .filter(|key| {
            key.starts_with("ELECTRON_")
                || key.starts_with("SECOND_BRAIN_")
                || key.starts_with("NOTOLIBRA_")
                || key.starts_with("CHROME_")
                || key.starts_with("CEF_")
                || key == "NODE_OPTIONS"
                || key == "GOOGLE_API_KEY"
        })
        .collect()
}

/// The login shell (`$SHELL -l`); `NOTOLIBRA_TERMINAL_SHELL` replaces it
/// (as `SECOND_BRAIN_TERMINAL_SHELL` does in the Electron app).
fn shell() -> (PathBuf, Vec<String>) {
    if let Ok(shell) = std::env::var("NOTOLIBRA_TERMINAL_SHELL") {
        return (PathBuf::from(shell), Vec::new());
    }
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    (PathBuf::from(shell), vec!["-l".into()])
}

fn rgb(color: Hsla) -> Rgb {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    Rgb { r: byte(c.r), g: byte(c.g), b: byte(c.b) }
}

pub fn hsla(color: Rgb) -> Hsla {
    Hsla::from(Rgba { r: color.r as f32 / 255., g: color.g as f32 / 255., b: color.b as f32 / 255., a: 1. })
}

/// The theme's terminal colours (`theme()`): the note surface and text,
/// the caret, and xterm.js's ANSI palette.
pub fn palette(cx: &App) -> Palette {
    use note_model::palette::Var;
    let c = crate::appearance::colors(cx);
    Palette { foreground: rgb(c[Var::NoteText]), background: rgb(c[Var::NoteSurface]), cursor: rgb(c[Var::NoteCaret]), cursor_text: rgb(c[Var::NoteSurface]), ansi: terminal_core::XTERM_ANSI }
}

/// The cell's size: Menlo 13 px ([`crate::code::MONO`]); xterm.js's width of `W`, and its height
/// at `lineHeight: 1.2`.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub width: Pixels,
    pub height: Pixels,
    pub font_size: Pixels,
}

/// `.terminal-surface .xterm { padding: 6px 4px 4px 10px }`, and the 10 px
/// scrollbar the fit addon leaves room for.
pub const PAD_TOP: f32 = 6.;
pub const PAD_RIGHT: f32 = 4.;
pub const PAD_BOTTOM: f32 = 4.;
pub const PAD_LEFT: f32 = 10.;
pub const SCROLLBAR: f32 = 10.;

pub struct TerminalPane {
    pub(crate) terminal: Option<Arc<Terminal>>,
    pub(crate) error: Option<String>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) cell: Option<Cell>,
    pub(crate) bounds: Bounds<Pixels>,
    /// A frame is wanted for new output (cleared when one is drawn).
    pub(crate) wanted: Arc<AtomicBool>,
    pub(crate) cursor_visible: bool,
    blink_epoch: u64,
    _blink: Option<Task<()>>,
    /// The size last sent to the shell, and when.
    pub(crate) fitted: (u16, u16, Instant),
    fit_task: Option<Task<()>>,
    pub(crate) selecting: bool,
    pub(crate) hovered_link: Option<(usize, usize, usize, String)>,
    /// Frames drawn, and the time the last one's rows took to read and lay
    /// out, for verification runs.
    pub frames: usize,
    pub prepaint: Duration,
    _events: Task<()>,
}

impl Focusable for TerminalPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TerminalPane {
    /// A terminal whose shell starts in `vault` at 80 × 24; the first frame
    /// fits it to the pane.
    pub fn new(vault: PathBuf, cx: &mut Context<Self>) -> TerminalPane {
        let (sender, mut receiver) = futures::channel::mpsc::unbounded::<TerminalEvent>();
        let wanted = Arc::new(AtomicBool::new(false));
        let flag = wanted.clone();
        let on_event: Arc<dyn Fn(TerminalEvent) + Send + Sync> = Arc::new(move |event| {
            // Output asks for one frame however much of it arrives.
            if event == TerminalEvent::Wakeup && flag.swap(true, Ordering::AcqRel) {
                return;
            }
            let _ = sender.unbounded_send(event);
        });
        let (program, args) = shell();
        let options = SpawnOptions {
            shell: program,
            args,
            cwd: vault,
            env: vec![
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
                ("TERM_PROGRAM".into(), "Notolibra".into()),
                ("LANG".into(), std::env::var("LANG").ok().filter(|l| !l.is_empty()).unwrap_or_else(|| "en_US.UTF-8".into())),
            ],
            unset: unset_variables(),
            columns: 80,
            lines: 24,
            cell_width: 8,
            cell_height: 16,
            scrollback: 5000,
        };
        let (terminal, error) = match Terminal::spawn(options, on_event) {
            Ok(terminal) => {
                terminal.set_palette(palette(cx));
                (Some(Arc::new(terminal)), None)
            }
            Err(error) => (None, Some(error.to_string())),
        };
        let events = cx.spawn(async move |this, cx| {
            while let Some(event) = receiver.next().await {
                let alive = this.update(cx, |this, cx| this.event(event, cx)).is_ok();
                if !alive {
                    break;
                }
            }
        });
        let mut this = TerminalPane {
            terminal,
            error,
            focus_handle: cx.focus_handle(),
            cell: None,
            bounds: Bounds::default(),
            wanted,
            cursor_visible: true,
            blink_epoch: 0,
            _blink: None,
            fitted: (80, 24, Instant::now() - Duration::from_secs(1)),
            fit_task: None,
            selecting: false,
            hovered_link: None,
            frames: 0,
            prepaint: Duration::ZERO,
            _events: events,
        };
        this.pause_blink(cx);
        // Palettes follow the theme.
        cx.observe_global::<crate::appearance::Appearance>(|this, cx| {
            if let Some(terminal) = &this.terminal {
                terminal.set_palette(palette(cx));
            }
            cx.notify();
        })
        .detach();
        this
    }

    /// Ends the shell this pane started (its tab closed).
    pub fn shutdown(&mut self) {
        if let Some(terminal) = &self.terminal {
            terminal.shutdown();
        }
    }

    pub fn terminal(&self) -> Option<&Arc<Terminal>> {
        self.terminal.as_ref()
    }

    fn event(&mut self, event: TerminalEvent, cx: &mut Context<Self>) {
        match event {
            TerminalEvent::Wakeup | TerminalEvent::Title(_) => cx.notify(),
            TerminalEvent::Bell => {}
            TerminalEvent::Exited(code) => {
                if let Some(terminal) = &self.terminal {
                    let code = code.filter(|c| *c != 0).map(|c| format!(" with code {c}")).unwrap_or_default();
                    terminal.inject(format!("\r\n\x1b[2m[The shell exited{code}. Press any key to start a new one.]\x1b[0m\r\n").as_bytes());
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn pause_blink(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        self.blink_epoch += 1;
        let epoch = self.blink_epoch;
        // xterm.js blinks every 600 ms.
        self._blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(600)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.blink_epoch != epoch {
                            return false;
                        }
                        this.cursor_visible = !this.cursor_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    /// Fits the shell to the pane: at most every 100 ms while it is being
    /// resized, and once more at the final size (the Electron pane's refit).
    pub(crate) fn fit(&mut self, columns: u16, lines: u16, cx: &mut Context<Self>) {
        let (Some(terminal), Some(cell)) = (self.terminal.clone(), self.cell) else { return };
        if (columns, lines) == (self.fitted.0, self.fitted.1) {
            self.fit_task = None;
            return;
        }
        let since = self.fitted.2.elapsed();
        if since >= Duration::from_millis(100) {
            terminal.resize(columns, lines, f32::from(cell.width).round() as u16, f32::from(cell.height).round() as u16);
            self.fitted = (columns, lines, Instant::now());
            self.fit_task = None;
            return;
        }
        if self.fit_task.is_none() {
            let wait = Duration::from_millis(100) - since;
            self.fit_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| {
                    this.fit_task = None;
                    this.fitted.2 = Instant::now() - Duration::from_secs(1);
                    cx.notify();
                });
            }));
        }
    }

    /// Keys: ⌘ shortcuts are the app's except ⌘C (with a selection), ⌘V
    /// and ⌘K; text goes through the input handler; the rest is encoded.
    pub(crate) fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        let keystroke = &event.keystroke;
        if terminal.exited().is_some() {
            if !keystroke.modifiers.platform {
                self.restart(cx);
                cx.stop_propagation();
            }
            return;
        }
        let modifiers = terminal_core::input::Modifiers {
            shift: keystroke.modifiers.shift,
            alt: keystroke.modifiers.alt,
            control: keystroke.modifiers.control,
            command: keystroke.modifiers.platform,
        };
        // Plain text is the input handler's (input methods, ⌥ characters).
        let text = keystroke.key_char.as_deref();
        let special = matches!(keystroke.key.as_str(), "enter" | "backspace" | "tab" | "escape" | "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" | "delete" | "insert")
            || keystroke.key.starts_with('f') && keystroke.key.len() > 1 && keystroke.key[1..].chars().all(|c| c.is_ascii_digit());
        if !special && !modifiers.control && !modifiers.command && text.is_some() {
            return;
        }
        let app_cursor = terminal.snapshot(false).app_cursor;
        if let Some(bytes) = terminal_core::input::key_bytes(&keystroke.key, text, modifiers, app_cursor) {
            terminal.clear_selection();
            terminal.write(bytes);
            self.pause_blink(cx);
            cx.stop_propagation();
            cx.notify();
        }
        let _ = window;
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal
            && let Err(error) = terminal.restart()
        {
            self.error = Some(error.to_string());
        }
        cx.notify();
    }

    pub(crate) fn copy(&mut self, cx: &mut Context<Self>) {
        match self.terminal.as_ref().and_then(|t| t.selection_text()) {
            Some(text) => service::copy(text, cx),
            None => cx.propagate(),
        }
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        if let Some(text) = service::paste_text(cx).filter(|t| !t.is_empty()) {
            let bracketed = terminal.snapshot(false).bracketed_paste;
            terminal.write(terminal_core::input::paste_bytes(&text, bracketed));
        }
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        log::debug!("terminal: clear");
        if let Some(terminal) = &self.terminal {
            terminal.clear();
        }
        cx.notify();
    }

    /// The cell under a window position: row, column, and whether it is the
    /// cell's right half.
    pub(crate) fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize, bool)> {
        let cell = self.cell?;
        let x = f32::from(position.x - self.bounds.left() - px(PAD_LEFT)) / f32::from(cell.width);
        let y = f32::from(position.y - self.bounds.top() - px(PAD_TOP)) / f32::from(cell.height);
        let (columns, lines) = self.terminal.as_ref()?.size();
        let column = (x.max(0.) as usize).min(columns.saturating_sub(1));
        let row = (y.max(0.) as usize).min(lines.saturating_sub(1));
        Some((row, column, x.fract() >= 0.5))
    }

    pub(crate) fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let Some(terminal) = self.terminal.clone() else { return };
        let Some((row, column, right)) = self.cell_at(event.position) else { return };
        let snapshot = terminal.snapshot(true);
        // A program that reads the mouse gets it, unless ⇧ or ⌥ forces a selection.
        if snapshot.mouse_reporting && !event.modifiers.shift && !event.modifiers.alt {
            let modifiers = terminal_core::input::Modifiers { control: event.modifiers.control, ..Default::default() };
            if let Some(bytes) = terminal_core::input::mouse_bytes(terminal_core::input::MouseButton::Left, true, false, column, row, modifiers, snapshot.sgr_mouse) {
                terminal.write(bytes);
            }
            return;
        }
        if let Some((link_row, start, end, url)) = self.hovered_link.clone()
            && link_row == row
            && (start..end).contains(&column)
            && event.click_count == 1
        {
            cx.emit(TerminalPaneEvent::OpenUrl(url));
            return;
        }
        if event.modifiers.shift && terminal.has_selection() {
            terminal.select_to(row, column, right);
        } else {
            let kind = match event.click_count {
                n if n >= 3 => SelectionKind::Lines,
                2 => SelectionKind::Word,
                _ => SelectionKind::Simple,
            };
            terminal.select_start(row, column, right, kind);
        }
        self.selecting = true;
        cx.notify();
    }

    pub(crate) fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        let Some(terminal) = self.terminal.clone() else { return };
        // Above or below the pane: scroll the scrollback with the selection.
        if position.y < self.bounds.top() {
            terminal.scroll(1);
        } else if position.y > self.bounds.bottom() {
            terminal.scroll(-1);
        }
        if let Some((row, column, right)) = self.cell_at(position) {
            terminal.select_to(row, column, right);
        }
        cx.notify();
    }

    pub(crate) fn mouse_up(&mut self, event: &MouseUpEvent, _cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        if !self.selecting {
            let snapshot = terminal.snapshot(true);
            if snapshot.mouse_reporting
                && let Some((row, column, _)) = self.cell_at(event.position)
                && let Some(bytes) = terminal_core::input::mouse_bytes(terminal_core::input::MouseButton::Left, false, false, column, row, Default::default(), snapshot.sgr_mouse)
            {
                terminal.write(bytes);
            }
        }
        self.selecting = false;
    }

    /// The pointer over the output: a web link under it is underlined and
    /// opens on click (`WebLinksAddon`).
    pub(crate) fn mouse_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        let found = self.cell_at(position).and_then(|(row, column, _)| {
            let snapshot = terminal.snapshot(false);
            let text = &snapshot.rows.get(row)?.text;
            terminal_core::input::find_links(text).into_iter().find(|(start, end, _)| (*start..*end).contains(&column)).map(|(start, end, url)| (row, start, end, url))
        });
        if found != self.hovered_link {
            self.hovered_link = found;
            cx.notify();
        }
    }

    pub(crate) fn scroll_wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let (Some(terminal), Some(cell)) = (self.terminal.clone(), self.cell) else { return };
        let delta = event.delta.pixel_delta(cell.height);
        let lines = (f32::from(delta.y) / f32::from(cell.height)).round() as i32;
        log::debug!("terminal: wheel {:?} = {lines} lines (cell {cell:?})", event.delta);
        if lines == 0 {
            return;
        }
        let snapshot = terminal.snapshot(false);
        if snapshot.mouse_reporting {
            if let Some((row, column, _)) = self.cell_at(event.position) {
                let button = if lines > 0 { terminal_core::input::MouseButton::WheelUp } else { terminal_core::input::MouseButton::WheelDown };
                for _ in 0..lines.unsigned_abs().min(10) {
                    if let Some(bytes) = terminal_core::input::mouse_bytes(button, true, false, column, row, Default::default(), snapshot.sgr_mouse) {
                        terminal.write(bytes);
                    }
                }
            }
        } else if snapshot.alt_screen && snapshot.alternate_scroll {
            // Full-screen programs (less, man) get arrow keys.
            let key = if lines > 0 { "up" } else { "down" };
            for _ in 0..lines.unsigned_abs().min(10) {
                if let Some(bytes) = terminal_core::input::key_bytes(key, None, Default::default(), snapshot.app_cursor) {
                    terminal.write(bytes);
                }
            }
        } else {
            terminal.scroll(lines);
        }
        cx.notify();
    }

    fn context_menu(pane: Entity<TerminalPane>, menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, cx: &mut Context<gpui_kit::component::menu::PopupMenu>) -> gpui_kit::component::menu::PopupMenu {
        use gpui_kit::component::{Icon, menu::PopupMenuItem};
        let selected = pane.read(cx).terminal.as_ref().is_some_and(|t| t.has_selection());
        let item = |label: &'static str, icon: &'static str, disabled: bool, action: fn(&mut TerminalPane, &mut Context<TerminalPane>)| {
            let pane = pane.clone();
            PopupMenuItem::new(label).disabled(disabled).icon(Icon::empty().path(format!("icons/{icon}.svg"))).on_click(move |_, _, cx| pane.update(cx, |pane, cx| action(pane, cx)))
        };
        menu.item(item("Copy", "copy", !selected, |pane, cx| pane.copy(cx)))
            .item(item("Paste", "clipboard-paste", false, |pane, cx| pane.paste(cx)))
            .item(item("Clear", "eraser", false, |pane, cx| pane.clear(cx)))
            .item(item("New terminal", "plus", false, |_, cx| cx.emit(TerminalPaneEvent::NewTerminal)))
    }
}

impl Render for TerminalPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::menu::ContextMenuExt as _;
        use note_model::palette::Var;
        let c = crate::appearance::colors(cx).clone();
        let entity = cx.entity();
        let root = div()
            .id("terminal-pane")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(c[Var::NoteSurface])
            .on_action(cx.listener(|this, _: &CopySelection, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &PasteText, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &Clear, _, cx| this.clear(cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key_down(event, window, cx)))
            .child(element::TerminalElement { pane: cx.entity() })
            .children(self.error.clone().map(|error| {
                div()
                    .absolute()
                    .left(px(12.))
                    .right(px(12.))
                    .bottom(px(12.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(c[Var::WarningSurface])
                    .border_1()
                    .border_color(c[Var::WarningBorder])
                    .text_color(c[Var::Text])
                    .text_size(px(12.))
                    .child(format!("The terminal could not start: {error}"))
            }));
        root.context_menu(move |menu, window, cx| TerminalPane::context_menu(entity.clone(), menu, window, cx))
    }
}

impl EntityInputHandler for TerminalPane {
    fn text_for_range(&mut self, _: std::ops::Range<usize>, _: &mut Option<std::ops::Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    /// Typed text, and what an input method commits.
    fn replace_text_in_range(&mut self, _: Option<std::ops::Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        if terminal.exited().is_some() {
            self.restart(cx);
            return;
        }
        if !text.is_empty() {
            terminal.clear_selection();
            terminal.write(text.as_bytes().to_vec());
            self.pause_blink(cx);
            cx.notify();
        }
    }

    /// A composition in progress isn't sent until it is committed.
    fn replace_and_mark_text_in_range(&mut self, _: Option<std::ops::Range<usize>>, _: &str, _: Option<std::ops::Range<usize>>, _: &mut Window, _: &mut Context<Self>) {}

    fn bounds_for_range(&mut self, _: std::ops::Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let (terminal, cell) = (self.terminal.as_ref()?, self.cell?);
        let cursor = terminal.snapshot(true).cursor?;
        Some(Bounds::new(
            point(self.bounds.left() + px(PAD_LEFT) + cell.width * cursor.column as f32, self.bounds.top() + px(PAD_TOP) + cell.height * cursor.row as f32),
            size(cell.width, cell.height),
        ))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        true
    }
}
