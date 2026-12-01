//! What a [`super::CodeEditor`] shows and does, chosen by the surface that
//! embeds it (October 31, 2026: Macklin asked that the code editor be "a
//! reusable modular (+opt-in) component that is adapted to all
//! code-writing surfaces in the app"). Each switch turns one part on; the
//! presets are the surfaces' usual choices:
//!
//! - [`EditorFeatures::full`]: the Code applet.
//! - [`EditorFeatures::plain`]: a Learn code question (line numbers and
//!   colours, no language features).
//! - [`EditorFeatures::no_language`]: a Code tab opened from Learn (the
//!   applet's editor, without language features).
//! - [`EditorFeatures::cell`]: a notebook cell (no line numbers, grows with
//!   its text, language features).
//! - [`EditorFeatures::read_only`]: code shown in chat and outputs.
//!
//! Language features also need the document to have a language server
//! (Settings → Code → Use language servers, ⌥L).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorFeatures {
    /// Line numbers in the gutter.
    pub line_numbers: bool,
    /// Fold arrows in the gutter, and folding keys.
    pub folding: bool,
    /// Syntax colours.
    pub colors: bool,
    /// Completion, hover, signature help, go to definition, formatting and
    /// problem underlines, from the document's language server.
    pub language: bool,
    /// The cursor's line shaded.
    pub current_line: bool,
    /// Indentation guides.
    pub indent_guides: bool,
    /// Other places the word at the cursor appears, shaded.
    pub occurrences: bool,
    /// The scrollbars (with their problem and match marks).
    pub scrollbars: bool,
    /// Find and replace (⌘F) and go to line (⌃G).
    pub find: bool,
    /// Long lines wrap: `None` follows Settings → Code → Wrap long lines.
    pub wrap: Option<bool>,
    /// As tall as its text (no scrolling inside): cells and blocks in a page.
    pub grow: bool,
    /// Grown, never fewer rows than this.
    pub min_rows: usize,
    /// Text can be selected and copied but not changed.
    pub read_only: bool,
    /// The caret, selections and what follows them (the word's other
    /// places, the matching bracket) show only while the editor has focus:
    /// one of many editors on a page (notebook cells), where only the one in
    /// use should show them.
    pub focus_only: bool,
    /// Another key context beside `CodeEditor`, so the surface can bind
    /// keys of its own over the editor's (a notebook cell's ⇧↵ and ⌘↵).
    pub context: Option<&'static str>,
    /// A right-click menu with Add to chat (⌘L: the selection with its
    /// file and lines, or the file) and the clipboard: Code panes and
    /// notebook cells, whose pane the workspace reads the selection from.
    pub chat_menu: bool,
}

impl EditorFeatures {
    /// The Code applet's: everything.
    pub const fn full() -> Self {
        EditorFeatures {
            line_numbers: true,
            folding: true,
            colors: true,
            language: true,
            current_line: true,
            indent_guides: true,
            occurrences: true,
            scrollbars: true,
            find: true,
            wrap: None,
            grow: false,
            min_rows: 1,
            read_only: false,
            focus_only: false,
            context: None,
            chat_menu: true,
        }
    }

    /// A Learn code question's: editing in monospace with line numbers and
    /// syntax colours, but no problems, completion or other language
    /// features (November 1, 2026: Macklin asked for colours here).
    pub const fn plain() -> Self {
        EditorFeatures { language: false, indent_guides: false, chat_menu: false, ..Self::full() }
    }

    /// A Code tab opened by Learn's Open in Code: the Code applet's editor
    /// without problems, completion or other language features, so an
    /// exercise is worked without suggestions. Other Code tabs keep them.
    pub const fn no_language() -> Self {
        EditorFeatures { language: false, ..Self::full() }
    }

    /// A notebook cell's: colours and language features, no line numbers,
    /// as tall as its text.
    pub const fn cell() -> Self {
        EditorFeatures {
            line_numbers: false,
            folding: false,
            scrollbars: false,
            find: false,
            grow: true,
            current_line: false,
            focus_only: true,
            context: Some("NotebookCell"),
            ..Self::full()
        }
    }

    /// Code shown, not edited (outputs, previews): colours only.
    #[allow(dead_code)]
    pub const fn read_only() -> Self {
        EditorFeatures {
            line_numbers: false,
            folding: false,
            language: false,
            current_line: false,
            indent_guides: false,
            occurrences: false,
            scrollbars: false,
            find: false,
            wrap: Some(false),
            grow: true,
            read_only: true,
            chat_menu: false,
            ..Self::full()
        }
    }

    /// Whether anything is drawn in the gutter.
    pub fn gutter(&self) -> bool {
        self.line_numbers || self.folding
    }
}

impl Default for EditorFeatures {
    fn default() -> Self {
        Self::full()
    }
}
