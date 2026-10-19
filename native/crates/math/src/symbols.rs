//! `symbols.ts`: the no-argument commands and single characters KaTeX knows,
//! per mode. The data is generated into `tables.rs`.

use crate::parse_node::Mode;
use crate::tables::{SYMBOLS_MATH, SYMBOLS_TEXT};
use std::collections::HashMap;
use std::sync::LazyLock;

/// `SymbolFont`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolFont {
    Main,
    Ams,
}

/// `Group` (`atoms.ts`): the six atom families plus the non-atom groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Bin,
    Close,
    Inner,
    Open,
    Punct,
    Rel,
    AccentToken,
    MathOrd,
    OpToken,
    Spacing,
    TextOrd,
}

impl Group {
    /// `isAtom`.
    pub fn is_atom(self) -> bool {
        matches!(self, Group::Bin | Group::Close | Group::Inner | Group::Open | Group::Punct | Group::Rel)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Symbol {
    pub font: SymbolFont,
    pub group: Group,
    pub replace: Option<&'static str>,
}

type Table = HashMap<&'static str, Symbol>;

fn table(rows: &'static [(&'static str, SymbolFont, Group, Option<&'static str>)]) -> Table {
    rows.iter().map(|&(name, font, group, replace)| (name, Symbol { font, group, replace })).collect()
}

static MATH: LazyLock<Table> = LazyLock::new(|| table(SYMBOLS_MATH));
static TEXT: LazyLock<Table> = LazyLock::new(|| table(SYMBOLS_TEXT));

/// `symbols[mode][name]`.
pub fn get(mode: Mode, name: &str) -> Option<&'static Symbol> {
    match mode {
        Mode::Math => MATH.get(name),
        Mode::Text => TEXT.get(name),
    }
}

/// `Object.hasOwn(ligatures, text)`.
pub fn is_ligature(text: &str) -> bool {
    crate::tables::LIGATURES.contains(&text)
}
