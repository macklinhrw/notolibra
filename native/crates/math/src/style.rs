//! `Style.ts`: TeX's eight math styles.

/// A style by KaTeX's id: D, Dc, T, Tc, S, Sc, SS, SSc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style(pub u8);

const SUP: [u8; 8] = [4, 5, 4, 5, 6, 7, 6, 7];
const SUB: [u8; 8] = [5, 5, 5, 5, 7, 7, 7, 7];
const FRAC_NUM: [u8; 8] = [2, 3, 4, 5, 6, 7, 6, 7];
const FRAC_DEN: [u8; 8] = [3, 3, 5, 5, 7, 7, 7, 7];
const CRAMP: [u8; 8] = [1, 1, 3, 3, 5, 5, 7, 7];
const TEXT: [u8; 8] = [0, 1, 2, 3, 2, 3, 2, 3];

impl Style {
    pub const DISPLAY: Style = Style(0);
    pub const TEXT: Style = Style(2);
    pub const SCRIPT: Style = Style(4);
    pub const SCRIPTSCRIPT: Style = Style(6);

    pub fn id(self) -> u8 {
        self.0
    }
    /// 0 display, 1 text, 2 script, 3 scriptscript.
    pub fn size(self) -> u8 {
        self.0 / 2
    }
    pub fn cramped(self) -> bool {
        self.0 % 2 == 1
    }
    pub fn sup(self) -> Style {
        Style(SUP[self.0 as usize])
    }
    pub fn sub(self) -> Style {
        Style(SUB[self.0 as usize])
    }
    pub fn frac_num(self) -> Style {
        Style(FRAC_NUM[self.0 as usize])
    }
    pub fn frac_den(self) -> Style {
        Style(FRAC_DEN[self.0 as usize])
    }
    pub fn cramp(self) -> Style {
        Style(CRAMP[self.0 as usize])
    }
    pub fn text(self) -> Style {
        Style(TEXT[self.0 as usize])
    }
    /// Script or scriptscript style.
    pub fn is_tight(self) -> bool {
        self.size() >= 2
    }
}
