//! Keys as the engine sees them, independent of gpui, and Vim's key
//! notation (`d2w<Esc>`, `<C-r>a`, `<S-Tab>`, `<D-s>`), which macros store
//! in registers and tests and keymaps write.

use std::fmt;

/// A key without its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A character as typed, Shift already applied (`A`, not Shift-`a`).
    /// Space is `Char(' ')`.
    Char(char),
    Escape,
    Enter,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F35.
    Function(u8),
}

/// A key and its modifiers. `shift` only matters for keys that aren't
/// characters (`<S-Tab>`); a character carries its own case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub ctrl: bool,
    /// Option.
    pub alt: bool,
    pub shift: bool,
    /// Command.
    pub cmd: bool,
}

impl Key {
    pub const fn new(code: KeyCode) -> Key {
        Key { code, ctrl: false, alt: false, shift: false, cmd: false }
    }

    pub const fn char(c: char) -> Key {
        Key::new(KeyCode::Char(c))
    }

    /// Control and a character (`<C-w>`): the character is lowercased.
    pub fn ctrl(c: char) -> Key {
        Key { ctrl: true, ..Key::char(c.to_ascii_lowercase()) }
    }

    pub const fn esc() -> Key {
        Key::new(KeyCode::Escape)
    }

    /// The plain character, when the key is one with no Control, Option or
    /// Command.
    pub fn plain_char(&self) -> Option<char> {
        match self.code {
            KeyCode::Char(c) if !self.ctrl && !self.alt && !self.cmd => Some(c),
            _ => None,
        }
    }

    /// Whether the key is Control and `c`.
    pub fn is_ctrl(&self, c: char) -> bool {
        self.ctrl && !self.alt && !self.cmd && self.code == KeyCode::Char(c)
    }

    /// Escape, `<C-[>` or `<C-c>`: what leaves insert and visual modes.
    pub fn is_escape(&self) -> bool {
        (self.code == KeyCode::Escape && !self.cmd && !self.alt) || self.is_ctrl('[') || self.is_ctrl('c')
    }

    /// The text a key types into a register or a literal insert.
    pub(crate) fn typed_text(&self) -> Option<String> {
        if self.cmd || self.alt {
            return None;
        }
        match self.code {
            KeyCode::Char(c) if !self.ctrl => Some(c.to_string()),
            // Control characters, as Vim's CTRL-V inserts them.
            KeyCode::Char(c) if c.is_ascii_alphabetic() => Some(char::from(c.to_ascii_lowercase() as u8 - b'a' + 1).to_string()),
            KeyCode::Enter => Some("\n".into()),
            KeyCode::Tab => Some("\t".into()),
            _ => None,
        }
    }
}

impl From<char> for Key {
    fn from(c: char) -> Key {
        Key::char(c)
    }
}

const NAMES: &[(&str, KeyCode)] = &[
    ("Esc", KeyCode::Escape),
    ("Escape", KeyCode::Escape),
    ("CR", KeyCode::Enter),
    ("Enter", KeyCode::Enter),
    ("Return", KeyCode::Enter),
    ("BS", KeyCode::Backspace),
    ("Backspace", KeyCode::Backspace),
    ("Del", KeyCode::Delete),
    ("Delete", KeyCode::Delete),
    ("Tab", KeyCode::Tab),
    ("Left", KeyCode::Left),
    ("Right", KeyCode::Right),
    ("Up", KeyCode::Up),
    ("Down", KeyCode::Down),
    ("Home", KeyCode::Home),
    ("End", KeyCode::End),
    ("PageUp", KeyCode::PageUp),
    ("PageDown", KeyCode::PageDown),
    ("Space", KeyCode::Char(' ')),
    ("lt", KeyCode::Char('<')),
    ("Bslash", KeyCode::Char('\\')),
    ("Bar", KeyCode::Char('|')),
];

/// An error in key notation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotationError(pub String);

impl fmt::Display for NotationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (Vim key notation: characters as typed, and <Esc> <CR> <BS> <Del> <Tab> <Space> <lt> <Left> <Right> <Up> <Down> <Home> <End> <PageUp> <PageDown> <F1>, with C- S- A- (or M-) and D- (Command) prefixes)",
            self.0
        )
    }
}

impl std::error::Error for NotationError {}

/// Parses Vim key notation: `d2w<Esc>` is five keys.
pub fn parse_keys(notation: &str) -> Result<Vec<Key>, NotationError> {
    let mut keys = Vec::new();
    let mut rest = notation;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some(close) = rest[1..].find('>')
            && close > 0
            && let Some(key) = parse_bracketed(&rest[1..1 + close])
        {
            keys.push(key?);
            rest = &rest[close + 2..];
            continue;
        }
        keys.push(Key::char(c));
        rest = &rest[c.len_utf8()..];
    }
    Ok(keys)
}

/// `<…>` contents: `None` when it isn't a key name (so `<` is typed).
fn parse_bracketed(inner: &str) -> Option<Result<Key, NotationError>> {
    let mut key = Key::new(KeyCode::Escape);
    let mut name = inner;
    loop {
        let bytes = name.as_bytes();
        if bytes.len() > 2 && bytes[1] == b'-' {
            match bytes[0].to_ascii_uppercase() {
                b'C' => key.ctrl = true,
                b'S' => key.shift = true,
                b'A' | b'M' => key.alt = true,
                b'D' => key.cmd = true,
                _ => break,
            }
            name = &name[2..];
        } else {
            break;
        }
    }
    let modified = key.ctrl || key.shift || key.alt || key.cmd;
    if let Some(&(_, code)) = NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        key.code = code;
    } else if let Some(n) = name.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=35).contains(n)) {
        key.code = KeyCode::Function(n);
    } else if name.chars().count() == 1 && modified {
        let c = name.chars().next().expect("one char");
        key.code = KeyCode::Char(if key.ctrl { c.to_ascii_lowercase() } else { c });
        if key.shift && c.is_alphabetic() {
            key.code = KeyCode::Char(c.to_uppercase().next().unwrap_or(c));
            key.shift = false;
        }
    } else if modified {
        return Some(Err(NotationError(format!("unknown key <{inner}>"))));
    } else {
        return None;
    }
    Some(Ok(key))
}

impl fmt::Display for Key {
    /// Vim notation: plain characters as themselves, the rest in `<…>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.code {
            KeyCode::Char(' ') => "Space".to_string(),
            KeyCode::Char('<') => "lt".to_string(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Function(n) => format!("F{n}"),
            code => NAMES.iter().find(|(_, c)| *c == code).map(|(n, _)| n.to_string()).unwrap_or_default(),
        };
        let modified = self.ctrl || self.alt || self.cmd || (self.shift && !matches!(self.code, KeyCode::Char(_)));
        if !modified
            && let KeyCode::Char(c) = self.code
            && c != '<'
        {
            return write!(f, "{c}");
        }
        if !modified && self.code == KeyCode::Char(' ') {
            return f.write_str(" ");
        }
        f.write_str("<")?;
        if self.ctrl {
            f.write_str("C-")?;
        }
        if self.shift && !matches!(self.code, KeyCode::Char(_)) {
            f.write_str("S-")?;
        }
        if self.alt {
            f.write_str("A-")?;
        }
        if self.cmd {
            f.write_str("D-")?;
        }
        write!(f, "{name}>")
    }
}

/// Keys written back in notation.
pub fn format_keys(keys: &[Key]) -> String {
    keys.iter().map(|k| k.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_round_trips() {
        let keys = parse_keys("d2w<Esc><C-r>a<S-Tab><D-s><lt>x<Space>é").unwrap();
        assert_eq!(keys.len(), 12);
        assert_eq!(keys[3], Key::esc());
        assert_eq!(keys[4], Key::ctrl('r'));
        assert!(keys[6].shift && keys[6].code == KeyCode::Tab);
        assert!(keys[7].cmd);
        assert_eq!(keys[8], Key::char('<'));
        assert_eq!(format_keys(&keys), "d2w<Esc><C-r>a<S-Tab><D-s><lt>x é");
        assert_eq!(parse_keys("a<b").unwrap().len(), 3);
        assert!(parse_keys("<C-Nope>").is_err());
        assert!(Key::ctrl('[').is_escape());
    }
}
