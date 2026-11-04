//! The Electron app's colour themes (`src/styles.css` `:root`,
//! `src/settings/themes.css`; provenance in docs/theme-references.md), as
//! the CSS defines them: the base `:root` variables, the roles derived from
//! them with `color-mix(in srgb, …)`, and each theme's overrides. A theme's
//! table is consulted before `:root`'s, and every `var()` is resolved
//! against the theme, as custom properties resolve on the root element, so
//! a derived role follows a theme's base colours unless the theme sets it.
//!
//! Variables that `:root` leaves unset (`--note-h1`, `--editor-text`, …)
//! stay `None`; the accessors at the bottom apply the fallbacks the CSS
//! writes where each is used (`var(--note-h1, var(--note-text))`).

use std::ops::Index;

/// An sRGB colour with straight (not premultiplied) alpha, each channel in
/// 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0., g: 0., b: 0., a: 0. };
    pub const WHITE: Color = Color { r: 1., g: 1., b: 1., a: 1. };

    /// `#rrggbb`.
    pub const fn rgb(hex: u32) -> Color {
        Color::rgba((hex << 8) | 0xff)
    }

    /// `#rrggbbaa`.
    pub const fn rgba(hex: u32) -> Color {
        Color {
            r: ((hex >> 24) & 0xff) as f32 / 255.,
            g: ((hex >> 16) & 0xff) as f32 / 255.,
            b: ((hex >> 8) & 0xff) as f32 / 255.,
            a: (hex & 0xff) as f32 / 255.,
        }
    }

    /// The colour at 8 bits per channel, as Chromium paints and reads it
    /// back (`getImageData`).
    pub fn quantized(self) -> Color {
        let q = |v: f32| (v.clamp(0., 1.) * 255.).round() / 255.;
        Color { r: q(self.r), g: q(self.g), b: q(self.b), a: q(self.a) }
    }

    /// `0xrrggbbaa`, rounded to 8 bits per channel.
    pub fn to_rgba(self) -> u32 {
        let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
        (q(self.r) << 24) | (q(self.g) << 16) | (q(self.b) << 8) | q(self.a)
    }

    /// This colour painted over `backdrop` (source-over); opaque when the
    /// backdrop is.
    pub fn over(self, backdrop: Color) -> Color {
        let a = self.a + backdrop.a * (1. - self.a);
        if a <= 0. {
            return Color::TRANSPARENT;
        }
        let channel = |s: f32, d: f32| (s * self.a + d * backdrop.a * (1. - self.a)) / a;
        Color { r: channel(self.r, backdrop.r), g: channel(self.g, backdrop.g), b: channel(self.b, backdrop.b), a }
    }

    /// WCAG relative luminance of the opaque colour.
    pub fn luminance(self) -> f32 {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

/// `color-mix(in srgb, a p, b)` with `p` in 0–1 (`b` takes the rest), as
/// CSS Color 5 defines it: the channels are interpolated premultiplied by
/// alpha, so mixing with `transparent` keeps the colour and scales its
/// alpha.
pub fn mix(a: Color, p: f32, b: Color) -> Color {
    let q = 1. - p;
    let alpha = a.a * p + b.a * q;
    if alpha <= 0. {
        return Color::TRANSPARENT;
    }
    let channel = |x: f32, y: f32| (x * a.a * p + y * b.a * q) / alpha;
    Color { r: channel(a.r, b.r), g: channel(a.g, b.g), b: channel(a.b, b.b), a: alpha }
}

/// The WCAG contrast ratio of `foreground` painted over the opaque
/// `background`, both at 8 bits per channel, as
/// `archive/electron/scripts/test-theme-contrast.mjs` measures it.
pub fn contrast(foreground: Color, background: Color) -> f32 {
    let background = Color { a: 1., ..background.quantized() };
    let foreground = foreground.quantized().over(background);
    let (x, y) = (foreground.luminance(), background.luminance());
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// A built-in theme (`themeIds` in `src/shared/settings.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeId {
    #[default]
    SecondBrain,
    TokyoNight,
    Gruvbox,
    Solarized,
}

impl ThemeId {
    /// The chooser's order.
    pub const ALL: [ThemeId; 4] = [ThemeId::SecondBrain, ThemeId::TokyoNight, ThemeId::Gruvbox, ThemeId::Solarized];

    /// The id stored in `settings.md` (and `data-theme`).
    pub fn id(self) -> &'static str {
        match self {
            ThemeId::SecondBrain => "second-brain",
            ThemeId::TokyoNight => "tokyo-night",
            ThemeId::Gruvbox => "gruvbox",
            ThemeId::Solarized => "solarized",
        }
    }

    /// The chooser's label (`themes` in `src/shared/settings.ts`).
    pub fn label(self) -> &'static str {
        match self {
            ThemeId::SecondBrain => "Second Brain",
            ThemeId::TokyoNight => "Tokyo Night",
            ThemeId::Gruvbox => "Gruvbox Dark",
            ThemeId::Solarized => "Solarized Dark",
        }
    }

    pub fn from_id(id: &str) -> Option<ThemeId> {
        ThemeId::ALL.into_iter().find(|theme| theme.id() == id)
    }

    fn overrides(self) -> &'static [(Var, Expr)] {
        match self {
            ThemeId::SecondBrain => &[],
            ThemeId::TokyoNight => TOKYO_NIGHT,
            ThemeId::Gruvbox => GRUVBOX,
            ThemeId::Solarized => SOLARIZED,
        }
    }
}

macro_rules! vars {
    ($($(#[$doc:meta])* $name:ident = $css:literal,)*) => {
        /// A CSS custom property of the palette.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Var {
            $($(#[$doc])* $name,)*
        }

        impl Var {
            pub const ALL: &[Var] = &[$(Var::$name,)*];

            /// The property's name, such as `--note-link`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Var::$name => $css,)*
                }
            }
        }
    };
}

vars! {
    Window = "--window",
    Sidebar = "--sidebar",
    Pane = "--pane",
    Hover = "--hover",
    Border = "--border",
    Text = "--text",
    Muted = "--muted",
    Accent = "--accent",
    NoteSurface = "--note-surface",
    NoteText = "--note-text",
    NoteMuted = "--note-muted",
    NoteLink = "--note-link",
    NoteCaret = "--note-caret",
    NoteCode = "--note-code",
    /// `:root`'s value; the app shell replaces it with `--note-guide`
    /// (see [`Palette::list_guide`]).
    NoteListGuide = "--note-list-guide",
    NoteCheckboxBorder = "--note-checkbox-border",
    AccentSoft = "--accent-soft",
    Green = "--green",
    Warning = "--warning",
    AccentInk = "--accent-ink",
    AccentHover = "--accent-hover",
    LinkHover = "--link-hover",
    Selection = "--selection",
    Scrollbar = "--scrollbar",
    ControlBorder = "--control-border",
    QuietHover = "--quiet-hover",
    LinkSoft = "--link-soft",
    LinkActive = "--link-active",
    DropFill = "--drop-fill",
    WarningSurface = "--warning-surface",
    WarningBorder = "--warning-border",
    NoteSecondary = "--note-secondary",
    MentionHover = "--mention-hover",
    MentionText = "--mention-text",
    MentionLink = "--mention-link",
    MentionMatchText = "--mention-match-text",
    InterfaceLink = "--interface-link",
    ToolActiveText = "--tool-active-text",
    ToolActiveSurface = "--tool-active-surface",
    ToolHoverText = "--tool-hover-text",
    ToolHover = "--tool-hover",
    TabActiveSurface = "--tab-active-surface",
    TabActiveText = "--tab-active-text",
    TabFocusRing = "--tab-focus-ring",
    TabHoverSurface = "--tab-hover-surface",
    TabHoverText = "--tab-hover-text",
    HoverText = "--hover-text",
    ListHover = "--list-hover",
    ListHoverText = "--list-hover-text",
    Danger = "--danger",
    SyntaxKeyword = "--syntax-keyword",
    SyntaxName = "--syntax-name",
    SyntaxNumber = "--syntax-number",
    SyntaxString = "--syntax-string",
    SyntaxFunction = "--syntax-function",
    SyntaxOperator = "--syntax-operator",
    // Unset in `:root`: only some themes define these.
    SyntaxComment = "--syntax-comment",
    NoteCodeText = "--note-code-text",
    /// Bold text (and, without `--note-italic`, italic text).
    NoteEmphasis = "--note-emphasis",
    NoteItalic = "--note-italic",
    /// Indentation guides, when the setting is on.
    NoteGuide = "--note-guide",
    NoteH1 = "--note-h1",
    NoteH2 = "--note-h2",
    NoteH3 = "--note-h3",
    NoteH4 = "--note-h4",
    NoteH5 = "--note-h5",
    NoteH6 = "--note-h6",
    /// Markdown source's text.
    EditorText = "--editor-text",
    SelectionText = "--selection-text",
    ButtonBackground = "--button-background",
    ButtonHover = "--button-hover",
}

/// A colour operand.
#[derive(Clone, Copy, Debug)]
enum Src {
    Hex(Color),
    Var(Var),
}

/// A variable's value: a colour, another variable, or a mix.
#[derive(Clone, Copy, Debug)]
enum Expr {
    Is(Src),
    /// `color-mix(in srgb, a p, b)`.
    Mix(Src, f32, Src),
}

const fn rgb(hex: u32) -> Expr {
    Expr::Is(Src::Hex(Color::rgb(hex)))
}

const fn rgba(hex: u32) -> Expr {
    Expr::Is(Src::Hex(Color::rgba(hex)))
}

const fn var(var: Var) -> Expr {
    Expr::Is(Src::Var(var))
}

/// `color-mix(in srgb, var(a) p%, var(b))`.
const fn mix_vars(a: Var, p: f32, b: Var) -> Expr {
    Expr::Mix(Src::Var(a), p, Src::Var(b))
}

const TRANSPARENT: Src = Src::Hex(Color::TRANSPARENT);
const WHITE: Src = Src::Hex(Color::WHITE);

use Var::*;

/// `:root` in src/styles.css and src/settings/themes.css: the Second Brain
/// theme, and every theme's derived roles.
const ROOT: &[(Var, Expr)] = &[
    (Window, rgb(0x121214)),
    (Sidebar, rgb(0x18181b)),
    (Pane, rgb(0x1f1f23)),
    (Hover, rgb(0x27272c)),
    (Border, rgb(0x303036)),
    (Text, rgb(0xececf1)),
    (Muted, rgb(0xa0a0ac)),
    (Accent, rgb(0x9aafff)),
    (NoteSurface, rgb(0x0a0b11)),
    (NoteText, rgb(0xdadada)),
    (NoteMuted, rgb(0x9999a5)),
    (NoteLink, rgb(0xa899cf)),
    (NoteCaret, rgb(0x7dcfff)),
    (NoteCode, rgb(0x1b1e2d)),
    (NoteListGuide, rgb(0x30303d)),
    (NoteCheckboxBorder, rgb(0x66666f)),
    (AccentSoft, rgb(0x272f47)),
    (Green, rgb(0x77d49e)),
    (Warning, rgb(0xe3b25b)),
    (AccentInk, rgb(0x151824)),
    // `color-mix(in srgb, var(--accent), white 18%)`.
    (AccentHover, Expr::Mix(Src::Var(Accent), 0.82, WHITE)),
    (LinkHover, Expr::Mix(Src::Var(NoteLink), 0.8, WHITE)),
    (Selection, mix_vars(NoteLink, 0.28, NoteSurface)),
    (Scrollbar, mix_vars(Muted, 0.4, Sidebar)),
    (ControlBorder, mix_vars(Muted, 0.48, Sidebar)),
    (QuietHover, Expr::Mix(Src::Var(Text), 0.04, TRANSPARENT)),
    (LinkSoft, Expr::Mix(Src::Var(NoteLink), 0.08, TRANSPARENT)),
    (LinkActive, Expr::Mix(Src::Var(NoteLink), 0.15, TRANSPARENT)),
    (DropFill, Expr::Mix(Src::Var(Accent), 0.13, TRANSPARENT)),
    (WarningSurface, mix_vars(Warning, 0.1, Sidebar)),
    (WarningBorder, mix_vars(Warning, 0.45, Sidebar)),
    (NoteSecondary, var(Muted)),
    (MentionHover, var(Hover)),
    (MentionText, var(NoteText)),
    (MentionLink, var(NoteLink)),
    (MentionMatchText, var(NoteText)),
    (InterfaceLink, var(NoteLink)),
    (ToolActiveText, var(Accent)),
    (ToolActiveSurface, mix_vars(Accent, 0.1, Sidebar)),
    (ToolHoverText, var(Text)),
    (ToolHover, mix_vars(Text, 0.12, Sidebar)),
    (TabActiveSurface, mix_vars(Text, 0.18, Sidebar)),
    (TabActiveText, var(Text)),
    (TabFocusRing, var(Accent)),
    (TabHoverSurface, var(ToolHover)),
    (TabHoverText, var(ToolHoverText)),
    (HoverText, var(Text)),
    (ListHover, mix_vars(Text, 0.14, Sidebar)),
    (ListHoverText, var(ToolHoverText)),
    (Danger, rgb(0xf08d93)),
    (SyntaxKeyword, rgb(0xc678dd)),
    (SyntaxName, rgb(0xe06c75)),
    (SyntaxNumber, rgb(0xe5c07b)),
    (SyntaxString, rgb(0x98c379)),
    (SyntaxFunction, rgb(0x61afef)),
    (SyntaxOperator, rgb(0x56b6c2)),
];

/// `:root[data-theme='tokyo-night']`.
const TOKYO_NIGHT: &[(Var, Expr)] = &[
    (MentionHover, rgb(0x292e42)),
    (MentionMatchText, rgb(0xc0caf5)),
    (Window, rgb(0x16161e)),
    (Sidebar, rgb(0x16161e)),
    (Pane, rgb(0x16161e)),
    (Hover, rgb(0x202330)),
    (Border, rgb(0x101014)),
    (Text, rgb(0xa9b1d6)),
    (Muted, rgb(0x9aa5ce)),
    (Accent, rgb(0x7aa2f7)),
    (NoteSurface, rgb(0x1a1b26)),
    (NoteText, rgb(0x9aa5ce)),
    (NoteMuted, rgb(0x787c99)),
    (NoteLink, rgb(0x73daca)),
    (NoteCaret, rgb(0xc0caf5)),
    (NoteCode, rgb(0x16161e)),
    (NoteCodeText, rgb(0xbb9af7)),
    (NoteEmphasis, rgb(0xc0caf5)),
    (NoteGuide, rgb(0x232433)),
    (NoteH1, rgb(0x89ddff)),
    (NoteH2, rgb(0x61bdf2)),
    (NoteH3, rgb(0x7aa2f7)),
    (NoteH4, rgb(0x6d91de)),
    (NoteH5, rgb(0x9aa5ce)),
    (NoteH6, rgb(0x747ca1)),
    (EditorText, rgb(0xa9b1d6)),
    (TabActiveText, rgb(0xc0caf5)),
    (NoteCheckboxBorder, rgb(0x545c7e)),
    (AccentSoft, rgba(0x3d59a144)),
    (Green, rgb(0x9ece6a)),
    (Warning, rgb(0xe0af68)),
    (Selection, rgba(0x515c7e4d)),
    (QuietHover, rgb(0x1e202e)),
    (ControlBorder, rgb(0x3b3e52)),
    (ButtonBackground, rgba(0x3d59a1dd)),
    (ButtonHover, rgba(0x3d59a1aa)),
    (AccentInk, rgb(0xffffff)),
    (Danger, rgb(0xdb4b4b)),
    (SyntaxKeyword, rgb(0xbb9af7)),
    (SyntaxName, rgb(0xc0caf5)),
    (SyntaxNumber, rgb(0xff9e64)),
    (SyntaxString, rgb(0x9ece6a)),
    (SyntaxFunction, rgb(0x7aa2f7)),
    (SyntaxOperator, rgb(0x89ddff)),
    (SyntaxComment, rgb(0x565f89)),
];

/// `:root[data-theme='gruvbox']`.
const GRUVBOX: &[(Var, Expr)] = &[
    (NoteSecondary, rgb(0xbdae93)),
    (MentionHover, rgb(0x3c3836)),
    (MentionLink, rgb(0xbdae93)),
    (InterfaceLink, rgb(0x83a598)),
    (Window, rgb(0x1d2021)),
    (Sidebar, rgb(0x282828)),
    (Pane, rgb(0x32302f)),
    (Hover, rgb(0x3c3836)),
    (Border, rgb(0x504945)),
    (Text, rgb(0xebdbb2)),
    (Muted, rgb(0xa89984)),
    (Accent, rgb(0xfabd2f)),
    (NoteSurface, rgb(0x282828)),
    (NoteText, rgb(0xebdbb2)),
    (NoteMuted, rgb(0x928374)),
    (NoteLink, rgb(0x928374)),
    (NoteCaret, rgb(0xebdbb2)),
    (NoteCode, rgb(0x32302f)),
    (NoteCodeText, rgb(0x8ec07c)),
    (NoteItalic, rgb(0xbdae93)),
    (NoteGuide, rgb(0x504945)),
    (NoteH1, rgb(0xb8bb26)),
    (NoteH2, rgb(0xb8bb26)),
    (NoteH3, rgb(0xfabd2f)),
    (NoteH4, rgb(0xfabd2f)),
    (NoteH5, rgb(0xfabd2f)),
    (NoteH6, rgb(0xfabd2f)),
    (NoteCheckboxBorder, rgb(0xa89984)),
    (AccentSoft, rgb(0x3c3836)),
    (Green, rgb(0xb8bb26)),
    (Warning, rgb(0xfabd2f)),
    (Selection, rgb(0x3c3836)),
    (SelectionText, rgb(0xfbf1c7)),
    (QuietHover, rgb(0x3c3836)),
    (ControlBorder, rgb(0x7c6f64)),
    (LinkHover, rgb(0xd3869b)),
    (AccentHover, rgb(0xebdbb2)),
    (AccentInk, rgb(0x282828)),
    (Danger, rgb(0xfb4934)),
    (SyntaxKeyword, rgb(0xfb4934)),
    (SyntaxName, rgb(0x83a598)),
    (SyntaxNumber, rgb(0xd3869b)),
    (SyntaxString, rgb(0xb8bb26)),
    (SyntaxFunction, rgb(0xb8bb26)),
    (SyntaxOperator, rgb(0xebdbb2)),
    (SyntaxComment, rgb(0x928374)),
];

/// `:root[data-theme='solarized']`.
const SOLARIZED: &[(Var, Expr)] = &[
    (HoverText, rgb(0xeee8d5)),
    (TabActiveText, rgb(0xeee8d5)),
    (TabFocusRing, rgb(0xeee8d5)),
    (TabActiveSurface, mix_vars(Text, 0.22, Sidebar)),
    (ToolActiveText, rgb(0xeee8d5)),
    (ToolHoverText, rgb(0xeee8d5)),
    (MentionHover, Expr::Mix(Src::Hex(Color::rgb(0x839496)), 0.14, Src::Hex(Color::rgb(0x002b36)))),
    (MentionText, rgb(0x93a1a1)),
    (MentionLink, rgb(0x93a1a1)),
    (MentionMatchText, rgb(0xeee8d5)),
    // Blue lifted toward base2: base-blue links are 4.1:1 on base03.
    (InterfaceLink, Expr::Mix(Src::Hex(Color::rgb(0x268bd2)), 0.6, Src::Hex(Color::rgb(0xeee8d5)))),
    (ButtonBackground, rgb(0x2aa198)),
    (ButtonHover, rgb(0x93a1a1)),
    (Window, rgb(0x002b36)),
    (Sidebar, rgb(0x073642)),
    (Pane, rgb(0x073642)),
    (Hover, var(ToolHover)),
    (Border, rgb(0x586e75)),
    (Text, rgb(0x93a1a1)),
    (Muted, rgb(0x93a1a1)),
    (Accent, rgb(0x268bd2)),
    (NoteSurface, rgb(0x002b36)),
    (NoteText, rgb(0x839496)),
    (NoteMuted, rgb(0x586e75)),
    (NoteLink, rgb(0x268bd2)),
    (NoteCaret, rgb(0x839496)),
    (NoteCode, rgb(0x073642)),
    (NoteCodeText, rgb(0xb58900)),
    (NoteEmphasis, rgb(0x839496)),
    (NoteGuide, rgb(0x586e75)),
    (NoteH1, rgb(0xcb4b16)),
    (NoteH2, rgb(0xcb4b16)),
    (NoteH3, rgb(0xcb4b16)),
    (NoteH4, rgb(0xcb4b16)),
    (NoteH5, rgb(0xcb4b16)),
    (NoteH6, rgb(0xcb4b16)),
    (NoteCheckboxBorder, rgb(0x657b83)),
    (AccentSoft, rgb(0x073642)),
    (Green, rgb(0x859900)),
    (Warning, rgb(0xb58900)),
    (Selection, rgb(0x073642)),
    (SelectionText, rgb(0x93a1a1)),
    (QuietHover, var(ToolHover)),
    (ControlBorder, rgb(0x586e75)),
    (LinkHover, rgb(0x2aa198)),
    (AccentHover, rgb(0x2aa198)),
    (AccentInk, rgb(0x002b36)),
    (Danger, rgb(0xdc322f)),
    (SyntaxKeyword, rgb(0x859900)),
    (SyntaxName, rgb(0x268bd2)),
    (SyntaxNumber, rgb(0x2aa198)),
    (SyntaxString, rgb(0x2aa198)),
    (SyntaxFunction, rgb(0x268bd2)),
    (SyntaxOperator, rgb(0x859900)),
    (SyntaxComment, rgb(0x586e75)),
];

/// A theme's resolved variables.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub theme: ThemeId,
    values: Vec<Option<Color>>,
}

impl Palette {
    pub fn new(theme: ThemeId) -> Palette {
        let values = Var::ALL.iter().map(|&var| resolve(theme, var, 0)).collect();
        Palette { theme, values }
    }

    /// The variable's value; `None` when the theme leaves it unset.
    pub fn get(&self, var: Var) -> Option<Color> {
        self.values[var as usize]
    }

    /// `var(--x, var(--fallback))`.
    pub fn or(&self, var: Var, fallback: Var) -> Color {
        self.get(var).unwrap_or(self[fallback])
    }

    /// A heading's colour, 1–6 (`var(--note-h1, var(--note-text))`).
    pub fn heading(&self, level: u8) -> Color {
        let var = [NoteH1, NoteH2, NoteH3, NoteH4, NoteH5, NoteH6][(level.clamp(1, 6) - 1) as usize];
        self.or(var, NoteText)
    }

    /// Markdown source's text (`.cm-content`: `var(--editor-text, var(--note-text))`).
    pub fn editor_text(&self) -> Color {
        self.or(EditorText, NoteText)
    }

    /// Inline code's text (`var(--note-code-text, var(--note-text))`).
    pub fn code_text(&self) -> Color {
        self.or(NoteCodeText, NoteText)
    }

    /// Bold text: `var(--note-emphasis, inherit)`; `None` inherits.
    pub fn strong(&self) -> Option<Color> {
        self.get(NoteEmphasis)
    }

    /// Italic text: `var(--note-italic, var(--note-emphasis, inherit))`.
    pub fn italic(&self) -> Option<Color> {
        self.get(NoteItalic).or(self.get(NoteEmphasis))
    }

    /// `::selection { color: var(--selection-text, var(--text)) }`.
    pub fn selection_text(&self) -> Color {
        self.or(SelectionText, Text)
    }

    /// `.tok-comment`: `var(--syntax-comment, var(--note-muted))`.
    pub fn syntax_comment(&self) -> Color {
        self.or(SyntaxComment, NoteMuted)
    }

    /// `button.primary`: `var(--button-background, var(--accent))`.
    pub fn button_background(&self) -> Color {
        self.or(ButtonBackground, Accent)
    }

    /// `button.primary:hover`: `var(--button-hover, var(--accent-hover))`.
    pub fn button_hover(&self) -> Color {
        self.or(ButtonHover, AccentHover)
    }

    /// `--note-list-guide` as `noteStyle` sets it on the app shell:
    /// `var(--note-guide, var(--border))`, or transparent with
    /// indentation guides off.
    pub fn list_guide(&self, indentation_guides: bool) -> Color {
        if indentation_guides { self.or(NoteGuide, Border) } else { Color::TRANSPARENT }
    }
}

impl Index<Var> for Palette {
    type Output = Color;

    /// A variable every theme sets (all of `:root`'s). Panics on one that
    /// `:root` leaves unset; use [`Palette::get`] or an accessor for those.
    fn index(&self, var: Var) -> &Color {
        self.values[var as usize].as_ref().unwrap_or_else(|| panic!("{} is unset in {}", var.name(), self.theme.id()))
    }
}

fn lookup(theme: ThemeId, var: Var) -> Option<Expr> {
    theme.overrides().iter().chain(ROOT).find(|(v, _)| *v == var).map(|(_, expr)| *expr)
}

fn resolve(theme: ThemeId, var: Var, depth: u32) -> Option<Color> {
    // The tables have no cycles; this guards a future edit that adds one.
    if depth > 16 {
        return None;
    }
    let source = |src: Src| match src {
        Src::Hex(color) => Some(color),
        Src::Var(other) => resolve(theme, other, depth + 1),
    };
    match lookup(theme, var)? {
        Expr::Is(src) => source(src),
        // A mix with an unset variable is invalid at computed-value time,
        // which leaves the variable unset.
        Expr::Mix(a, p, b) => Some(mix(source(a)?, p, source(b)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(color: Color) -> String {
        format!("#{:08x}", color.to_rgba())
    }

    #[test]
    fn mixes_as_css_does() {
        // Opaque mixes interpolate the channels.
        assert_eq!(hex(mix(Color::rgb(0x000000), 0.5, Color::rgb(0xffffff))), "#808080ff");
        assert_eq!(hex(mix(Color::rgb(0xa899cf), 0.28, Color::rgb(0x0a0b11))), "#363346ff");
        // `color-mix(in srgb, X p%, transparent)` keeps X and scales alpha.
        assert_eq!(hex(mix(Color::rgb(0xa899cf), 0.08, Color::TRANSPARENT)), "#a899cf14");
        assert_eq!(hex(mix(Color::rgb(0xececf1), 0.04, Color::TRANSPARENT)), "#ececf10a");
        // Premultiplied: a translucent operand pulls less than its share.
        let half_white = Color { a: 0.5, ..Color::WHITE };
        assert_eq!(hex(mix(half_white, 0.5, Color::rgb(0x000000))), "#555555bf");
        // Both transparent.
        assert_eq!(mix(Color::TRANSPARENT, 0.3, Color::TRANSPARENT), Color::TRANSPARENT);
    }

    #[test]
    fn composites_and_measures_contrast() {
        assert!((contrast(Color::rgb(0xffffff), Color::rgb(0x000000)) - 21.).abs() < 0.01);
        assert!((contrast(Color::rgb(0x777777), Color::rgb(0xffffff)) - 4.48).abs() < 0.01);
        let over = Color { a: 0.5, ..Color::WHITE }.over(Color::rgb(0x000000));
        assert_eq!(hex(over), "#808080ff");
    }

    #[test]
    fn resolves_root_and_theme_tables() {
        let base = Palette::new(ThemeId::SecondBrain);
        assert_eq!(hex(base[NoteSurface]), "#0a0b11ff");
        assert_eq!(hex(base[Selection]), "#363346ff");
        assert_eq!(hex(base[LinkSoft]), "#a899cf14");
        assert_eq!(base.get(NoteH1), None);
        assert_eq!(base.heading(1), base[NoteText]);
        assert_eq!(base.list_guide(true), base[Border]);
        assert_eq!(base.list_guide(false), Color::TRANSPARENT);
        // A derived role follows the theme's base colours.
        let tokyo = Palette::new(ThemeId::TokyoNight);
        assert_eq!(hex(tokyo[ToolHover]), hex(mix(Color::rgb(0xa9b1d6), 0.12, Color::rgb(0x16161e))));
        assert_eq!(hex(tokyo[Selection]), "#515c7e4d");
        assert_eq!(hex(tokyo.heading(6)), "#747ca1ff");
        assert_eq!(hex(tokyo.list_guide(true)), "#232433ff");
        // Solarized's hover is its tool hover, itself derived.
        let solarized = Palette::new(ThemeId::Solarized);
        assert_eq!(solarized[Hover], solarized[ToolHover]);
        assert_eq!(solarized[QuietHover], solarized[ToolHover]);
        assert_eq!(solarized[TabHoverSurface], solarized[ToolHover]);
        assert_eq!(hex(solarized.italic().unwrap()), "#839496ff");
        let gruvbox = Palette::new(ThemeId::Gruvbox);
        assert_eq!(hex(gruvbox.italic().unwrap()), "#bdae93ff");
        assert_eq!(gruvbox.strong(), None);
        assert_eq!(hex(gruvbox.selection_text()), "#fbf1c7ff");
        assert_eq!(hex(base.selection_text()), "#ececf1ff");
    }

    #[test]
    fn every_theme_sets_every_root_variable() {
        for theme in ThemeId::ALL {
            let palette = Palette::new(theme);
            for (var, _) in ROOT {
                assert!(palette.get(*var).is_some(), "{} unset in {}", var.name(), theme.id());
            }
            assert_eq!(ThemeId::from_id(theme.id()), Some(theme));
        }
        assert_eq!(ThemeId::from_id("dracula"), None);
    }
}
