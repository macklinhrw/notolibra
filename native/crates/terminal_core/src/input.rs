//! What keys, pastes and the mouse send to the shell, as xterm.js sends them
//! (`src/common/input/Keyboard.ts`'s `evaluateKeyboardEvent`, with its macOS
//! choices: Option types the character macOS composes, as the Electron
//! terminal leaves `macOptionIsMeta` off, except ⌥← and ⌥→, which move by
//! word), and the web links the Electron terminal's `WebLinksAddon` finds.

/// The modifiers a key arrived with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub command: bool,
}

impl Modifiers {
    /// xterm's modifier parameter: 1 plus shift 1, alt 2, control 4.
    fn parameter(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.control as u8
    }

    fn any(self) -> bool {
        self.shift || self.alt || self.control
    }
}

/// The bytes for a key, by gpui's key name (`left`, `enter`, `a`, `f5`…)
/// and the text it types (`key_char`), or `None` when the terminal doesn't
/// take it (⌘ shortcuts go to the app).
pub fn key_bytes(key: &str, text: Option<&str>, modifiers: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if modifiers.command {
        return None;
    }
    let csi = |code: &str, letter: char| -> Vec<u8> {
        if modifiers.any() {
            format!("\x1b[1;{}{letter}", modifiers.parameter()).into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{code}{letter}").into_bytes()
        }
    };
    let tilde = |number: u8| -> Vec<u8> {
        if modifiers.any() { format!("\x1b[{number};{}~", modifiers.parameter()).into_bytes() } else { format!("\x1b[{number}~").into_bytes() }
    };
    let bytes = match key {
        "enter" => if modifiers.alt { b"\x1b\r".to_vec() } else { b"\r".to_vec() },
        "backspace" => match (modifiers.control, modifiers.alt) {
            (true, _) => vec![0x08],
            (_, true) => b"\x1b\x7f".to_vec(),
            _ => vec![0x7f],
        },
        "tab" => if modifiers.shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() },
        "escape" => if modifiers.alt { b"\x1b\x1b".to_vec() } else { b"\x1b".to_vec() },
        // ⌥← and ⌥→ on macOS: back and forward a word (ESC b, ESC f).
        "left" if modifiers.alt && !modifiers.shift && !modifiers.control => b"\x1bb".to_vec(),
        "right" if modifiers.alt && !modifiers.shift && !modifiers.control => b"\x1bf".to_vec(),
        "up" => csi("", 'A'),
        "down" => csi("", 'B'),
        "right" => csi("", 'C'),
        "left" => csi("", 'D'),
        "home" => csi("", 'H'),
        "end" => csi("", 'F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" | "f2" | "f3" | "f4" => {
            let letter = (b'P' + key[1..].parse::<u8>().ok()? - 1) as char;
            if modifiers.any() { format!("\x1b[1;{}{letter}", modifiers.parameter()).into_bytes() } else { format!("\x1bO{letter}").into_bytes() }
        }
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        "space" if modifiers.control => vec![0],
        _ if modifiers.control => {
            // ⌃ with a letter or one of the punctuation keys xterm maps.
            let ch = key.chars().next()?;
            if key.chars().count() != 1 {
                return None;
            }
            let byte = match ch.to_ascii_lowercase() {
                c @ 'a'..='z' => c as u8 - b'a' + 1,
                '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' => 0x1f,
                '?' | '8' => 0x7f,
                _ => return text.map(|t| t.as_bytes().to_vec()),
            };
            if modifiers.alt { vec![0x1b, byte] } else { vec![byte] }
        }
        "space" => b" ".to_vec(),
        _ => return text.filter(|t| !t.is_empty()).map(|t| t.as_bytes().to_vec()),
    };
    Some(bytes)
}

/// Pasted text as the shell should get it: line breaks as carriage
/// returns, and wrapped in bracketed-paste markers when the shell asked
/// for them (xterm.js's `prepareTextForTerminal` and `bracketTextForPaste`).
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // A paste can't end the bracket early.
        let text = text.replace("\x1b[201~", "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// A mouse report for a program that asked for them (`vim`, `htop`):
/// SGR (`ESC [ < b ; x ; y M`) when it asked for that, else the original
/// X10 encoding. `column` and `row` are zero-based cells.
pub fn mouse_bytes(button: MouseButton, pressed: bool, motion: bool, column: usize, row: usize, modifiers: Modifiers, sgr: bool) -> Option<Vec<u8>> {
    let mut code: u32 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    if motion {
        code += 32;
    }
    code += 4 * modifiers.shift as u32 + 8 * modifiers.alt as u32 + 16 * modifiers.control as u32;
    if sgr {
        return Some(format!("\x1b[<{code};{};{}{}", column + 1, row + 1, if pressed { 'M' } else { 'm' }).into_bytes());
    }
    if !pressed {
        code = 3 + (code & !3);
    }
    let (x, y) = (column + 1 + 32, row + 1 + 32);
    if x > 255 || y > 255 {
        return None;
    }
    Some(vec![0x1b, b'[', b'M', (32 + code) as u8, x as u8, y as u8])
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
        let scheme = if rest.starts_with("https://") { 8 } else if rest.starts_with("http://") { 7 } else { 0 };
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

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers { shift: false, alt: false, control: false, command: false };

    fn keys(key: &str, text: Option<&str>, modifiers: Modifiers) -> Option<Vec<u8>> {
        key_bytes(key, text, modifiers, false)
    }

    #[test]
    fn keys_send_what_xterm_js_sends() {
        assert_eq!(keys("a", Some("a"), NONE), Some(b"a".to_vec()));
        assert_eq!(keys("enter", None, NONE), Some(b"\r".to_vec()));
        assert_eq!(keys("backspace", None, NONE), Some(vec![0x7f]));
        assert_eq!(keys("tab", None, Modifiers { shift: true, ..NONE }), Some(b"\x1b[Z".to_vec()));
        assert_eq!(keys("up", None, NONE), Some(b"\x1b[A".to_vec()));
        assert_eq!(key_bytes("up", None, NONE, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(keys("left", None, Modifiers { alt: true, ..NONE }), Some(b"\x1bb".to_vec()));
        assert_eq!(keys("right", None, Modifiers { shift: true, ..NONE }), Some(b"\x1b[1;2C".to_vec()));
        assert_eq!(keys("delete", None, NONE), Some(b"\x1b[3~".to_vec()));
        assert_eq!(keys("f1", None, NONE), Some(b"\x1bOP".to_vec()));
        assert_eq!(keys("f5", None, NONE), Some(b"\x1b[15~".to_vec()));
        assert_eq!(keys("c", Some("c"), Modifiers { control: true, ..NONE }), Some(vec![3]));
        assert_eq!(keys("space", None, Modifiers { control: true, ..NONE }), Some(vec![0]));
        // ⌥ types what macOS composes.
        assert_eq!(keys("f", Some("ƒ"), Modifiers { alt: true, ..NONE }), Some("ƒ".as_bytes().to_vec()));
        // ⌘ is the app's.
        assert_eq!(keys("k", Some("k"), Modifiers { command: true, ..NONE }), None);
    }

    #[test]
    fn pastes_with_carriage_returns_and_brackets() {
        assert_eq!(paste_bytes("a\nb\r\nc", false), b"a\rb\rc".to_vec());
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~xy\x1b[201~".to_vec());
    }

    #[test]
    fn mouse_reports_in_both_encodings() {
        assert_eq!(mouse_bytes(MouseButton::Left, true, false, 0, 0, NONE, true), Some(b"\x1b[<0;1;1M".to_vec()));
        assert_eq!(mouse_bytes(MouseButton::Left, false, false, 4, 2, NONE, true), Some(b"\x1b[<0;5;3m".to_vec()));
        assert_eq!(mouse_bytes(MouseButton::WheelDown, true, false, 0, 0, NONE, true), Some(b"\x1b[<65;1;1M".to_vec()));
        assert_eq!(mouse_bytes(MouseButton::Left, true, false, 0, 0, NONE, false), Some(vec![0x1b, b'[', b'M', 32, 33, 33]));
    }

    #[test]
    fn finds_web_links_without_trailing_punctuation() {
        assert_eq!(find_links("see https://example.com/a?b=1."), vec![(4, 29, "https://example.com/a?b=1".to_owned())]);
        assert_eq!(find_links("(http://x.org/y) and HTTPS://Z.io"), vec![(1, 15, "http://x.org/y".to_owned()), (21, 33, "HTTPS://Z.io".to_owned())]);
        assert!(find_links("nothttps://x and https:// alone").is_empty());
    }
}
