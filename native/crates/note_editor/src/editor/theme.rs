//! The note palette and fonts: the current theme's roles
//! (`crate::appearance`, from `src/styles.css` `:root` and
//! `src/settings/themes.css`) as the editor paints them, and the note font
//! the settings choose (`noteStyle` in `src/settings/context.tsx`).

use crate::appearance::Colors;
use gpui::{App, Hsla, SharedString, rgba};
use gpui_kit::gpui;
use note_model::palette::{ThemeId, Var};
use note_model::settings::{FontFamily, Settings};
use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct Theme {
    /// `--note-surface`.
    pub surface: Hsla,
    /// `--note-text`: Live preview's and Reading view's text.
    pub text: Hsla,
    /// Markdown source's text (`var(--editor-text, var(--note-text))`).
    pub source_text: Hsla,
    /// `--note-muted`.
    pub muted: Hsla,
    /// `--note-link`.
    pub link: Hsla,
    /// `--link-hover`.
    pub link_hover: Hsla,
    /// `--link-soft`: the tag tint.
    pub link_soft: Hsla,
    /// `--link-active`: the link colour at 15% (matching brackets, search matches).
    pub link_active: Hsla,
    /// `--note-caret`.
    pub caret: Hsla,
    /// `--note-code`.
    pub code_background: Hsla,
    /// Inline code, and fenced code in Reading view
    /// (`var(--note-code-text, var(--note-text))`).
    pub code_text: Hsla,
    /// H1–H6 (`var(--note-h1, var(--note-text))`…), in both views.
    pub headings: [Hsla; 6],
    /// Bold text (`var(--note-emphasis, inherit)`); `None` inherits.
    pub strong: Option<Hsla>,
    /// Italic text (`var(--note-italic, var(--note-emphasis, inherit))`).
    pub italic: Option<Hsla>,
    /// Selected text (`::selection { color: var(--selection-text, var(--text)) }`).
    pub selection_text: Hsla,
    /// `--note-list-guide` as `noteStyle` sets it: the theme's guide, or
    /// transparent with indentation guides off.
    pub list_guide: Hsla,
    /// `--note-checkbox-border`.
    pub checkbox_border: Hsla,
    /// The checked box's tick: `public/icons/task-check.svg` strokes
    /// `#0a0b11` in every theme.
    pub check_mark: Hsla,
    /// `.lp-highlight`: `#d6b94a40` in every theme (src/styles.css).
    pub highlight: Hsla,
    /// `--selection`.
    pub selection: Hsla,
    /// `--border`: quote bars and rules.
    pub border: Hsla,
    /// The note scroller's thumb (`--scrollbar`).
    pub scrollbar: Hsla,
    /// `--quiet-hover` (fold placeholders).
    pub quiet_hover: Hsla,
    /// `--syntax-*`: code token colours (One Dark in the default theme).
    pub syntax_keyword: Hsla,
    pub syntax_name: Hsla,
    pub syntax_function: Hsla,
    pub syntax_number: Hsla,
    pub syntax_operator: Hsla,
    pub syntax_string: Hsla,
    /// `var(--syntax-comment, var(--note-muted))`.
    pub syntax_comment: Hsla,
    /// `--danger`, for invalid tokens and due reminders.
    pub danger: Hsla,
    /// `--accent`: reminder chips, Markdown source's caret, focus outlines.
    pub accent: Hsla,
    /// `--muted` (the interface's, not `--note-muted`): a chip's repeat rule in Reading view.
    pub ui_muted: Hsla,
    /// `--text` and `--pane`: labels over embeds (the hover and Edit embed
    /// buttons).
    pub ui_text: Hsla,
    pub pane: Hsla,
    /// The note font (`--note-font-family`).
    pub body_family: SharedString,
    pub mono_family: SharedString,
}

impl Theme {
    /// The editor's colours from the theme, and its font from the settings.
    pub fn new(colors: &Colors, settings: &Settings, mono_family: SharedString) -> Theme {
        let c = |var: Var| colors[var];
        Theme {
            surface: c(Var::NoteSurface),
            text: c(Var::NoteText),
            source_text: colors.editor_text(),
            muted: c(Var::NoteMuted),
            link: c(Var::NoteLink),
            link_hover: c(Var::LinkHover),
            link_soft: c(Var::LinkSoft),
            link_active: c(Var::LinkActive),
            caret: c(Var::NoteCaret),
            code_background: c(Var::NoteCode),
            code_text: colors.code_text(),
            headings: [1, 2, 3, 4, 5, 6].map(|level| colors.heading(level)),
            strong: colors.strong(),
            italic: colors.italic(),
            selection_text: colors.selection_text(),
            list_guide: colors.list_guide(settings.indentation_guides),
            checkbox_border: c(Var::NoteCheckboxBorder),
            check_mark: hex(0x0a0b11ff),
            highlight: hex(0xd6b94a40),
            selection: c(Var::Selection),
            border: c(Var::Border),
            // `* { scrollbar-color: var(--scrollbar) transparent }`.
            scrollbar: c(Var::Scrollbar),
            quiet_hover: c(Var::QuietHover),
            syntax_keyword: c(Var::SyntaxKeyword),
            syntax_name: c(Var::SyntaxName),
            syntax_function: c(Var::SyntaxFunction),
            syntax_number: c(Var::SyntaxNumber),
            syntax_operator: c(Var::SyntaxOperator),
            syntax_string: c(Var::SyntaxString),
            syntax_comment: colors.syntax_comment(),
            danger: c(Var::Danger),
            accent: c(Var::Accent),
            ui_muted: c(Var::Muted),
            ui_text: c(Var::Text),
            pane: c(Var::Pane),
            body_family: body_family(settings.font_family),
            mono_family,
        }
    }

    /// The theme and settings in effect.
    pub fn current(cx: &App) -> Theme {
        let appearance = crate::appearance::get(cx);
        Theme::new(&appearance.colors, &appearance.settings, mono_family(cx))
    }

    /// A heading's colour, 1–6.
    pub fn heading(&self, level: u8) -> Hsla {
        self.headings[(level.clamp(1, 6) - 1) as usize]
    }

    /// A code token's colour (`.tok-*` in src/styles.css).
    pub fn syntax(&self, class: code_highlight::TokenClass) -> Hsla {
        use code_highlight::TokenClass::*;
        match class {
            Keyword => self.syntax_keyword,
            Name => self.syntax_name,
            Function => self.syntax_function,
            Number => self.syntax_number,
            Operator => self.syntax_operator,
            Comment => self.syntax_comment,
            String => self.syntax_string,
            Invalid => self.danger,
        }
    }
}

/// `noteStyle`'s `--note-font-family`: the bundled Inter, the system font
/// (`-apple-system`) or Georgia.
pub fn body_family(family: FontFamily) -> SharedString {
    match family {
        FontFamily::Inter => "Inter".into(),
        FontFamily::System => ".SystemUIFont".into(),
        FontFamily::Serif => "Georgia".into(),
    }
}

fn hex(value: u32) -> Hsla {
    Hsla::from(rgba(value))
}

impl Default for Theme {
    /// Second Brain at the default settings, for pictures drawn outside a
    /// note (the math sheet).
    fn default() -> Self {
        Theme::new(&Colors::new(ThemeId::SecondBrain), &Settings::default(), "SF Mono".into())
    }
}

/// Registers the bundled Inter faces with gpui's text system.
pub fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../../app/assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../../app/assets/fonts/Inter-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../../../app/assets/fonts/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../../app/assets/fonts/Inter-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../../app/assets/fonts/Inter-SemiBoldItalic.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::warn!("cannot load the Inter fonts: {error:#}");
    }
    // The Electron editor's code font is `'SF Mono', Menlo`. macOS keeps SF
    // Mono inside Terminal.app; its licence doesn't allow bundling it, so it
    // is loaded from there when present (Menlo otherwise).
    let dir = std::path::Path::new("/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts");
    let mono: Vec<Cow<'static, [u8]>> =
        ["SF-Mono-Regular.otf", "SF-Mono-RegularItalic.otf", "SF-Mono-Medium.otf", "SF-Mono-Bold.otf", "SF-Mono-BoldItalic.otf"]
            .iter()
            .filter_map(|name| std::fs::read(dir.join(name)).ok())
            .map(Cow::Owned)
            .collect();
    if !mono.is_empty()
        && let Err(error) = cx.text_system().add_fonts(mono)
    {
        log::warn!("cannot load SF Mono: {error:#}");
    }
}

/// The code font family: SF Mono when it loaded, else Menlo. Listing the
/// system's fonts takes about 170 ms, and every note pane asks twice, so the
/// answer is kept (fonts load once, in `init`).
pub fn mono_family(cx: &App) -> SharedString {
    static FAMILY: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
    FAMILY
        .get_or_init(|| {
            let available = cx.text_system().all_font_names();
            if available.iter().any(|name| name == "SF Mono") { "SF Mono".into() } else { "Menlo".into() }
        })
        .clone()
}
