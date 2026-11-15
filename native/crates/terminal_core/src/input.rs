//! What keys, pastes and the mouse send to the shell, through Ghostty's
//! encoders as T3 Code sends them (`ghostty_key_encoder_*`,
//! `ghostty_mouse_encoder_*`, `ghostty_paste_encode`): the legacy xterm
//! encodings, and the Kitty keyboard protocol or SGR mouse reports when a
//! program asks for them. On macOS Option types the character macOS
//! composes (`macos-option-as-alt` off, as the Electron terminal leaves
//! xterm.js's `macOptionIsMeta` off), except ⌥←, ⌥→ and ⌥⌫, which move and
//! delete by word as in Ghostty's and xterm.js's defaults. Also the web
//! links the Electron terminal's `WebLinksAddon` finds.

use crate::ffi::*;
use std::ffi::{c_char, c_int};

/// The modifiers a key or click arrived with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub command: bool,
}

impl Modifiers {
    fn mods(self) -> GhosttyMods {
        (if self.shift { MODS_SHIFT } else { 0 })
            | (if self.control { MODS_CTRL } else { 0 })
            | (if self.alt { MODS_ALT } else { 0 })
            | (if self.command { MODS_SUPER } else { 0 })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyAction {
    #[default]
    Press,
    /// Held down.
    Repeat,
    Release,
}

/// A key, by gpui's name for it (`left`, `enter`, `a`, `f5`…) and the
/// text it types (`key_char`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Key<'a> {
    pub key: &'a str,
    pub text: Option<&'a str>,
    pub modifiers: Modifiers,
    pub action: KeyAction,
}

/// Ghostty's physical key (its W3C `KeyboardEvent.code` order in
/// `key/event.h`) and the unshifted character, for gpui's key name.
fn physical(key: &str) -> (c_int, Option<char>) {
    const DIGITS: &str = ")!@#$%^&*(";
    let single = key.chars().next().filter(|_| key.chars().count() == 1);
    if let Some(c) = single {
        let lower = c.to_ascii_lowercase();
        let code = match lower {
            'a'..='z' => Some(20 + (lower as u8 - b'a') as c_int),
            '0'..='9' => Some(6 + (lower as u8 - b'0') as c_int),
            _ => DIGITS.find(c).map(|i| 6 + i as c_int),
        };
        if let Some(code) = code {
            let unshifted = match lower {
                'a'..='z' | '0'..='9' => lower,
                _ => (b'0' + (code - 6) as u8) as char,
            };
            return (code, Some(unshifted));
        }
        let (code, unshifted) = match c {
            '`' | '~' => (1, '`'),
            '\\' | '|' => (2, '\\'),
            '[' | '{' => (3, '['),
            ']' | '}' => (4, ']'),
            ',' | '<' => (5, ','),
            '=' | '+' => (16, '='),
            '-' | '_' => (46, '-'),
            '.' | '>' => (47, '.'),
            '\'' | '"' => (48, '\''),
            ';' | ':' => (49, ';'),
            '/' | '?' => (50, '/'),
            ' ' => (63, ' '),
            _ => return (0, Some(c)),
        };
        return (code, Some(unshifted));
    }
    let code = match key {
        "backspace" => 53,
        "enter" => 58,
        "space" => 63,
        "tab" => 64,
        "delete" => 68,
        "end" => 69,
        "home" => 71,
        "insert" => 72,
        "pagedown" => 73,
        "pageup" => 74,
        "down" => 75,
        "left" => 76,
        "right" => 77,
        "up" => 78,
        "escape" => 120,
        _ => match key.strip_prefix('f').and_then(|n| n.parse::<c_int>().ok()) {
            Some(n @ 1..=25) => 120 + n,
            _ => 0,
        },
    };
    (code, (key == "space").then_some(' '))
}

/// Encodes keys for one terminal (an encoder and a reusable event).
pub(crate) struct KeyEncoder {
    encoder: GhosttyKeyEncoder,
    event: GhosttyKeyEvent,
}

/// An encoder's output into a buffer: `None` when it produced nothing.
fn encoded(mut encode: impl FnMut(*mut c_char, usize, &mut usize) -> GhosttyResult) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; 128];
    let mut len = 0usize;
    let mut result = encode(buffer.as_mut_ptr().cast(), buffer.len(), &mut len);
    if result == OUT_OF_SPACE && len > buffer.len() {
        buffer.resize(len, 0);
        result = encode(buffer.as_mut_ptr().cast(), buffer.len(), &mut len);
    }
    (result == SUCCESS && len > 0).then(|| {
        buffer.truncate(len);
        buffer
    })
}

// SAFETY: used by one thread at a time, under the session's lock.
unsafe impl Send for KeyEncoder {}

impl KeyEncoder {
    pub fn new() -> KeyEncoder {
        let (mut encoder, mut event) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: out-pointers for two handles.
        unsafe {
            assert_eq!(ghostty_key_encoder_new(std::ptr::null(), &mut encoder), SUCCESS);
            assert_eq!(ghostty_key_event_new(std::ptr::null(), &mut event), SUCCESS);
        }
        KeyEncoder { encoder, event }
    }

    /// The bytes for a key in the terminal's current modes, or `None` when
    /// the terminal doesn't take it (⌘ shortcuts are the app's) or it
    /// sends nothing (a release outside the Kitty protocol).
    pub fn encode(&mut self, terminal: GhosttyTerminal, kitty_flags: u8, key: &Key) -> Option<Vec<u8>> {
        let m = key.modifiers;
        if m.command {
            return None;
        }
        // ⌥←, ⌥→ (back and forward a word: ESC b, ESC f) and ⌥⌫ (delete a
        // word), as Ghostty's macOS keybindings and xterm.js send them,
        // unless a program asked for Kitty's keys.
        if kitty_flags == 0 && m.alt && !m.shift && !m.control && key.action != KeyAction::Release {
            match key.key {
                "left" => return Some(b"\x1bb".to_vec()),
                "right" => return Some(b"\x1bf".to_vec()),
                "backspace" => return Some(b"\x1b\x7f".to_vec()),
                _ => {}
            }
        }
        let (code, unshifted) = physical(key.key);
        // The text before ⌃ is applied, and none for keys that type
        // control characters (Ghostty derives those itself).
        let text: Option<String> = match key.text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
            Some(text) => Some(text.to_owned()),
            None if m.control => {
                unshifted.filter(|c| !c.is_control()).map(|c| if m.shift { c.to_ascii_uppercase() } else { c }.to_string())
            }
            None => None,
        };
        let text = text.filter(|_| !matches!(key.key, "enter" | "tab" | "backspace" | "escape" | "delete"));
        // Shift is consumed by a character it typed (T3 Code's
        // `ghosttyConsumedMods`).
        let consumed =
            if m.shift && !m.control && !m.alt && text.as_deref().is_some_and(|t| t.chars().count() == 1) { MODS_SHIFT } else { 0 };
        let action = match key.action {
            KeyAction::Press => KEY_ACTION_PRESS,
            KeyAction::Repeat => KEY_ACTION_REPEAT,
            KeyAction::Release => KEY_ACTION_RELEASE,
        };
        // SAFETY: live handles; the text outlives the encode call.
        unsafe {
            ghostty_key_encoder_setopt_from_terminal(self.encoder, terminal);
            let option = OPTION_AS_ALT_FALSE;
            ghostty_key_encoder_setopt(self.encoder, KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT, (&option as *const c_int).cast());
            ghostty_key_event_set_action(self.event, action);
            ghostty_key_event_set_key(self.event, code);
            ghostty_key_event_set_mods(self.event, m.mods());
            ghostty_key_event_set_consumed_mods(self.event, consumed);
            ghostty_key_event_set_composing(self.event, false);
            ghostty_key_event_set_unshifted_codepoint(self.event, unshifted.map_or(0, |c| c as u32));
            match &text {
                Some(text) => ghostty_key_event_set_utf8(self.event, text.as_ptr().cast(), text.len()),
                None => ghostty_key_event_set_utf8(self.event, std::ptr::null(), 0),
            }
            let bytes = encoded(|buf, size, len| ghostty_key_encoder_encode(self.encoder, self.event, buf, size, len));
            ghostty_key_event_set_utf8(self.event, std::ptr::null(), 0);
            bytes
        }
    }
}

impl Drop for KeyEncoder {
    fn drop(&mut self) {
        // SAFETY: freed once.
        unsafe {
            ghostty_key_event_free(self.event);
            ghostty_key_encoder_free(self.encoder);
        }
    }
}

/// Pasted text as the shell should get it (Ghostty's `ghostty_paste_encode`,
/// as T3 Code pastes): unsafe control bytes made spaces, then wrapped in
/// bracketed-paste markers when the shell asked for them, else line breaks
/// as carriage returns. CR LF is one break, as xterm.js's
/// `prepareTextForTerminal` has it.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let mut data = text.replace("\r\n", "\n").into_bytes();
    let mut out = vec![0u8; data.len() + 16];
    let mut len = 0usize;
    // SAFETY: the input is modified in place; the output has room for the
    // input and both markers.
    let result =
        unsafe { ghostty_paste_encode(data.as_mut_ptr().cast(), data.len(), bracketed, out.as_mut_ptr().cast(), out.len(), &mut len) };
    if result != SUCCESS {
        return Vec::new();
    }
    out.truncate(len);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

/// A mouse event over the grid: `column` and `row` are in cells, with
/// fractions (Ghostty places SGR-pixel reports from them).
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    pub action: MouseAction,
    /// `None` for motion with no button held.
    pub button: Option<MouseButton>,
    pub column: f32,
    pub row: f32,
    pub modifiers: Modifiers,
}

/// Encodes mouse reports for one terminal.
pub(crate) struct MouseEncoder {
    encoder: GhosttyMouseEncoder,
    event: GhosttyMouseEvent,
    held: bool,
}

// SAFETY: as `KeyEncoder`.
unsafe impl Send for MouseEncoder {}

impl MouseEncoder {
    pub fn new() -> MouseEncoder {
        let (mut encoder, mut event) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: out-pointers for two handles.
        unsafe {
            assert_eq!(ghostty_mouse_encoder_new(std::ptr::null(), &mut encoder), SUCCESS);
            assert_eq!(ghostty_mouse_event_new(std::ptr::null(), &mut event), SUCCESS);
            // Motion is reported once per cell, as Ghostty does.
            let track = true;
            ghostty_mouse_encoder_setopt(encoder, MOUSE_ENCODER_OPT_TRACK_LAST_CELL, (&track as *const bool).cast());
        }
        MouseEncoder { encoder, event, held: false }
    }

    /// The report for a program that asked for them (`vim`, `htop`), in the
    /// mode and format it asked for; `None` when it wants none of this.
    pub fn encode(&mut self, terminal: GhosttyTerminal, size: (u16, u16, u16, u16), mouse: &Mouse) -> Option<Vec<u8>> {
        let (columns, lines, cell_width, cell_height) = (size.0 as u32, size.1 as u32, size.2.max(1) as u32, size.3.max(1) as u32);
        match mouse.action {
            MouseAction::Press if !matches!(mouse.button, Some(MouseButton::WheelUp | MouseButton::WheelDown)) => self.held = true,
            MouseAction::Release => self.held = false,
            _ => {}
        }
        let geometry = GhosttyMouseEncoderSize {
            size: std::mem::size_of::<GhosttyMouseEncoderSize>(),
            screen_width: columns * cell_width,
            screen_height: lines * cell_height,
            cell_width,
            cell_height,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        };
        let position = GhosttyMousePosition { x: mouse.column.max(0.) * cell_width as f32, y: mouse.row.max(0.) * cell_height as f32 };
        // SAFETY: live handles and values of the documented types.
        unsafe {
            ghostty_mouse_encoder_setopt_from_terminal(self.encoder, terminal);
            ghostty_mouse_encoder_setopt(self.encoder, MOUSE_ENCODER_OPT_SIZE, (&geometry as *const GhosttyMouseEncoderSize).cast());
            ghostty_mouse_encoder_setopt(self.encoder, MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED, (&self.held as *const bool).cast());
            ghostty_mouse_event_set_action(
                self.event,
                match mouse.action {
                    MouseAction::Press => MOUSE_ACTION_PRESS,
                    MouseAction::Release => MOUSE_ACTION_RELEASE,
                    MouseAction::Motion => MOUSE_ACTION_MOTION,
                },
            );
            match mouse.button {
                None => ghostty_mouse_event_clear_button(self.event),
                Some(button) => ghostty_mouse_event_set_button(
                    self.event,
                    match button {
                        MouseButton::Left => MOUSE_BUTTON_LEFT,
                        MouseButton::Middle => MOUSE_BUTTON_MIDDLE,
                        MouseButton::Right => MOUSE_BUTTON_RIGHT,
                        MouseButton::WheelUp => MOUSE_BUTTON_FOUR,
                        MouseButton::WheelDown => MOUSE_BUTTON_FIVE,
                    },
                ),
            }
            ghostty_mouse_event_set_mods(self.event, mouse.modifiers.mods());
            ghostty_mouse_event_set_position(self.event, position);
            encoded(|buf, size, len| ghostty_mouse_encoder_encode(self.encoder, self.event, buf, size, len))
        }
    }
}

impl Drop for MouseEncoder {
    fn drop(&mut self) {
        // SAFETY: freed once.
        unsafe {
            ghostty_mouse_event_free(self.event);
            ghostty_mouse_encoder_free(self.encoder);
        }
    }
}

/// The web links in a line of terminal text (`WebLinksAddon`'s pattern:
/// `https?://` then anything but spaces, quotes and brackets, not ending in
/// punctuation). Ranges are in characters, which are cells for ASCII text.
pub fn find_links(line: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = line.chars().collect();
    let inside = |c: char| !c.is_whitespace() && !"\"'!*(){}|\\^<>`".contains(c);
    let last = |c: char| !c.is_whitespace() && !"\"':,.!?{}|\\^~[]`()<>".contains(c);
    let mut links = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..chars.len().min(i + 8)].iter().collect::<String>().to_ascii_lowercase();
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            0
        };
        let boundary = i == 0 || !chars[i - 1].is_alphanumeric();
        if scheme == 0 || !boundary {
            i += 1;
            continue;
        }
        let mut end = i + scheme;
        while end < chars.len() && inside(chars[end]) {
            end += 1;
        }
        while end > i + scheme && !last(chars[end - 1]) {
            end -= 1;
        }
        if end > i + scheme {
            links.push((i, end, chars[i..end].iter().collect()));
        }
        i = end.max(i + 1);
    }
    links
}

/// A web link over one or more rows: `(row, first column, end column)` per
/// row it covers, and its URL.
pub type Link = (Vec<(usize, usize, usize)>, String);

/// The web link at `(row, column)` among `rows`, which may go on across
/// soft-wrapped rows (a long URL the terminal broke at its width), each row
/// `columns` cells.
pub fn link_at(rows: &[crate::Row], columns: usize, row: usize, column: usize) -> Option<Link> {
    rows.get(row)?;
    let mut first = row;
    while first > 0 && rows[first - 1].wrapped {
        first -= 1;
    }
    let mut last = row;
    while last + 1 < rows.len() && rows[last].wrapped {
        last += 1;
    }
    // One char per cell, each row padded to the width, so an index maps
    // back to a cell.
    let text: String =
        rows[first..=last].iter().map(|r| format!("{:<columns$}", r.text.chars().take(columns).collect::<String>())).collect();
    let at = (row - first) * columns + column;
    let (start, end, url) = find_links(&text).into_iter().find(|(start, end, _)| (*start..*end).contains(&at))?;
    let cells = (start / columns..=(end - 1) / columns)
        .map(|r| (first + r, start.max(r * columns) - r * columns, end.min((r + 1) * columns) - r * columns))
        .collect();
    Some((cells, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pastes_with_carriage_returns_and_brackets() {
        assert_eq!(paste_bytes("a\nb\r\nc", false), b"a\rb\rc".to_vec());
        assert_eq!(paste_bytes("x\ny", true), b"\x1b[200~x\ny\x1b[201~".to_vec());
        // A paste can't end the bracket early: its escape becomes a space.
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~x [201~y\x1b[201~".to_vec());
    }

    #[test]
    fn finds_web_links_without_trailing_punctuation() {
        assert_eq!(find_links("see https://example.com/a?b=1."), vec![(4, 29, "https://example.com/a?b=1".to_owned())]);
        assert_eq!(
            find_links("(http://x.org/y) and HTTPS://Z.io"),
            vec![(1, 15, "http://x.org/y".to_owned()), (21, 33, "HTTPS://Z.io".to_owned())]
        );
        assert!(find_links("nothttps://x and https:// alone").is_empty());
    }

    #[test]
    fn gpui_key_names_map_to_physical_keys() {
        assert_eq!(physical("a"), (20, Some('a')));
        assert_eq!(physical("A"), (20, Some('a')));
        assert_eq!(physical("1"), (7, Some('1')));
        assert_eq!(physical("!"), (7, Some('1')));
        assert_eq!(physical("-"), (46, Some('-')));
        assert_eq!(physical("enter"), (58, None));
        assert_eq!(physical("f5"), (125, None));
        assert_eq!(physical("up"), (78, None));
    }
}
