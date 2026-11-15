//! Vim's registers: unnamed, `"a`–`"z` (with `"A`–`"Z` appending), `"0`
//! (the last yank), `"1`–`"9` (the delete ring), `"-` (small deletes), `"_`
//! (black hole), the read-only `".` `":` `"/`, and `"+`/`"*`, which are the
//! system clipboard: the host reads it ([`super::VimHost::clipboard`]) and
//! the engine asks to write it ([`super::HostRequest::SetClipboard`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How a register's text goes back in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterKind {
    /// Characters, put inside a line.
    Chars,
    /// Whole lines (the text ends with `"\n"`), put above or below.
    Lines,
    /// A rectangle: one line of text per row, `width` screen columns wide.
    Block { width: usize },
}

/// A register's contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub kind: RegisterKind,
}

impl Register {
    pub fn chars(text: impl Into<String>) -> Register {
        Register { text: text.into(), kind: RegisterKind::Chars }
    }

    pub fn lines(text: impl Into<String>) -> Register {
        let mut text = text.into();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Register { text, kind: RegisterKind::Lines }
    }

    /// Text from outside (the clipboard): whole lines when it ends with a
    /// line break, as Vim reads the clipboard.
    pub fn from_clipboard(text: &str) -> Register {
        let text = crate::doc::normalize_line_breaks(text).into_owned();
        if text.ends_with('\n') { Register { text, kind: RegisterKind::Lines } } else { Register::chars(text) }
    }
}

/// Whether a register name is one the engine knows.
pub(crate) fn valid_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '"' | '-' | '_' | '+' | '*' | '.' | ':' | '/')
}

pub(crate) fn is_clipboard(c: char) -> bool {
    matches!(c, '+' | '*')
}

/// The named, numbered and unnamed registers, which a host can share
/// between engines ([`RegisterStore`]), as one Vim shares them between its
/// buffers.
#[derive(Debug, Default)]
struct Shared {
    named: HashMap<char, Register>,
    /// The register the unnamed one points at (Vim's `y_previous`).
    unnamed: Option<Register>,
}

/// A handle on registers `"a`–`"z`, `"0`–`"9`, `"-` and the unnamed one.
/// Every engine has its own until the host gives several the same store
/// ([`super::Vim::share_registers`]): the app's editors share one, so a
/// `"ayy` in a note puts with `"ap` in Code.
#[derive(Clone, Debug, Default)]
pub struct RegisterStore(Arc<Mutex<Shared>>);

impl RegisterStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether two handles are the same store.
    pub fn same(&self, other: &RegisterStore) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Registers {
    pub shared: RegisterStore,
    /// The last text inserted (`".`), the last command line (`":`), the last
    /// search (`"/`): each engine's own.
    pub inserted: Option<String>,
    pub command: Option<String>,
    pub search: Option<String>,
}

/// What writing a register asks of the host.
pub(crate) struct Written {
    /// Text for the system clipboard.
    pub clipboard: Option<String>,
}

impl Registers {
    /// Reads register `name` (`None`: the unnamed one). Clipboard registers
    /// come from `clipboard`; with `unnamed_clipboard`, the unnamed one does
    /// too unless the clipboard still holds what the engine last wrote.
    pub fn get(&self, name: Option<char>, clipboard: impl FnOnce() -> Option<String>, unnamed_clipboard: bool) -> Option<Register> {
        let name = name.unwrap_or('"');
        let shared = self.shared.lock();
        match name {
            '"' if unnamed_clipboard => match clipboard() {
                Some(text) if shared.unnamed.as_ref().is_none_or(|r| r.text != text) && !text.is_empty() => {
                    Some(Register::from_clipboard(&text))
                }
                _ => shared.unnamed.clone(),
            },
            '"' => shared.unnamed.clone(),
            '+' | '*' => clipboard().map(|text| match &shared.unnamed {
                Some(r) if r.text == text => r.clone(),
                _ => Register::from_clipboard(&text),
            }),
            '.' => self.inserted.clone().map(Register::chars),
            ':' => self.command.clone().map(Register::chars),
            '/' => self.search.clone().map(Register::chars),
            '_' => None,
            c => shared.named.get(&c.to_ascii_lowercase()).cloned(),
        }
    }

    /// Stores a yank (`delete: false`) or a deletion in register `name`, as
    /// Vim's `op_yank` and `op_delete` do: a yank also fills `"0`; a
    /// deletion of whole lines or over several lines shifts the `"1`–`"9`
    /// ring, a smaller one fills `"-`; a named register is set (or appended
    /// to, for capitals) and the unnamed one points at it.
    pub fn store(&mut self, name: Option<char>, reg: Register, delete: bool, unnamed_clipboard: bool) -> Written {
        let mut written = Written { clipboard: None };
        let mut shared = self.shared.lock();
        let shared = &mut *shared;
        match name {
            Some('_') => return written,
            Some(c) if c.is_ascii_uppercase() => {
                let lower = c.to_ascii_lowercase();
                let merged = match shared.named.remove(&lower) {
                    Some(old) => append(old, reg),
                    None => reg,
                };
                shared.named.insert(lower, merged.clone());
                shared.unnamed = Some(merged);
                return written;
            }
            Some(c) if c.is_ascii_lowercase() => {
                shared.named.insert(c, reg.clone());
                shared.unnamed = Some(reg);
                return written;
            }
            Some(c) if is_clipboard(c) => {
                written.clipboard = Some(reg.text.clone());
                shared.unnamed = Some(reg);
                return written;
            }
            _ => {}
        }
        if delete {
            let big = reg.kind != RegisterKind::Chars || reg.text.contains('\n');
            if big || name.is_some_and(|c| c.is_ascii_digit()) {
                for n in (b'1'..b'9').rev() {
                    if let Some(r) = shared.named.remove(&(n as char)) {
                        shared.named.insert((n + 1) as char, r);
                    }
                }
                shared.named.insert('1', reg.clone());
            } else {
                shared.named.insert('-', reg.clone());
            }
        } else {
            shared.named.insert('0', reg.clone());
        }
        if unnamed_clipboard {
            written.clipboard = Some(reg.text.clone());
        }
        shared.unnamed = Some(reg);
        written
    }

    /// Sets a register outright (macros, `:let`-like host use).
    pub fn set(&mut self, name: char, reg: Register) {
        let mut shared = self.shared.lock();
        if name.is_ascii_uppercase() {
            let lower = name.to_ascii_lowercase();
            let merged = match shared.named.remove(&lower) {
                Some(old) => append(old, reg),
                None => reg,
            };
            shared.named.insert(lower, merged);
        } else {
            shared.named.insert(name, reg);
        }
    }
}

/// `"A`-style append: lines onto lines, characters onto characters, and a
/// line break between when the kinds differ.
fn append(old: Register, new: Register) -> Register {
    match (old.kind, new.kind) {
        (RegisterKind::Chars, RegisterKind::Chars) => Register::chars(old.text + &new.text),
        (RegisterKind::Lines, _) => Register::lines(old.text + &new.text),
        (_, RegisterKind::Lines) => Register::lines(old.text + "\n" + &new.text),
        (_, RegisterKind::Block { width }) | (RegisterKind::Block { width }, _) => {
            Register { text: old.text + "\n" + &new.text, kind: RegisterKind::Block { width } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_store_is_one_set_of_registers() {
        let mut a = Registers::default();
        let mut b = Registers::default();
        a.store(Some('q'), Register::chars("alpha"), false, false);
        assert!(b.get(Some('q'), || None, false).is_none());
        b.shared = a.shared.clone();
        assert_eq!(b.get(Some('q'), || None, false).map(|r| r.text), Some("alpha".into()));
        // A delete in one is the ring and the unnamed register in both.
        b.store(None, Register::lines("line"), true, false);
        assert_eq!(a.get(Some('1'), || None, false).map(|r| r.text), Some("line\n".into()));
        assert_eq!(a.get(None, || None, false).map(|r| r.text), Some("line\n".into()));
        // `".` `":` `"/` stay each engine's own.
        a.inserted = Some("typed".into());
        assert!(b.get(Some('.'), || None, false).is_none());
        assert!(a.shared.same(&b.shared));
    }
}
