//! The default keymap: every action with a key, in the order the app's
//! modules were set up (bindings of one context on one element are bound
//! later to win: a notebook cell's ⌘↵ over the code editor's, Learn's Esc
//! over the note editor's).
//!
//! The regular mode is docs/research/keymaps.md §5 as decided on November
//! 3, 2026 (docs/product-design.md → Keymaps); each `.vim(..)` records the
//! keys §5 gives Vim mode (`space` is the leader), bound once the Vim layer
//! ships. Keys in `.keys(..)` are in both modes: the ⌘ layer, and regular
//! keys Vim mode keeps.
//!
//! Before November 3 these were `KeyBinding::new` calls in 32 files; the
//! table of them is docs/research/keymaps-inventory.md.

use super::Group::*;
use super::{Action, Release, action as a};

const GLOBAL: Option<&str> = None;
const WORKSPACE: Option<&str> = Some("PaneWorkspace");
const NOTE_TEXT: Option<&str> = Some("NotolibraEditor");
const CODE: Option<&str> = Some("CodeEditor");
const CODE_FIND: Option<&str> = Some("CodeFindBar");
const FILES: Option<&str> = Some("Explorer");
const PDF: Option<&str> = Some("PdfPane");
const CHAT: Option<&str> = Some("ChatPane");
const TERMINAL: Option<&str> = Some("TerminalPane");
const BROWSER: Option<&str> = Some("BrowserPane");
const PALETTE: Option<&str> = Some("SearchPalette");
const OUTLINE: Option<&str> = Some("OutlineTree");
const CALENDAR: Option<&str> = Some("CalendarGrid");
const GRAPH: Option<&str> = Some("GraphPane");
const GRAPH_LIST: Option<&str> = Some("GraphList");
const LAUNCHER_GRID: Option<&str> = Some("LauncherGrid");
const LAUNCHER_BUTTON: Option<&str> = Some("LauncherButton");
const LAUNCHER: Option<&str> = Some("Launcher");
const NOTEBOOK_CELL: Option<&str> = Some("NotebookCell");
/// A notebook, from a cell or from command mode.
const NOTEBOOK: Option<&str> = Some("Notebook");
/// A notebook's command mode: the notebook itself has the keys, not a
/// cell's editor or a field (docs/code.md → Notebook keys). Jupyter's
/// single letters live here, in regular mode through gpui and in Vim mode
/// through the Vim layer, where this context, deeper than the workspace's,
/// beats its `x`.
const NB_COMMAND_KEYS: &str = "Notebook && !CodeEditor && !Input";
const NB_COMMAND: Option<&str> = Some(NB_COMMAND_KEYS);

/// Vim keys for every pane, canvases included: ⌃W, ⌃hjkl, `:` and the
/// leader (`\` everywhere, Space where it isn't the view's own). The Vim
/// layer (`crate::vim_layer`) gives these only to normal-mode focus: never
/// to insert mode, a text field, the terminal or a page.
const VIM_PANES: &str = "PaneWorkspace";
/// Plain Vim keys of navigation normal (`x`, `gt`, `H`, `?`): not in views
/// that read their own letters (canvases, Feeds, Learn; the layer adds
/// `VimOwnKeys` to their stack, `vim_layer::table::OWN_KEY_VIEWS`).
const VIM_NAV: &str = "PaneWorkspace && !VimOwnKeys";
/// A pane whose text the second Escape left (`i` and `a` go back).
const TEXT_PANES: &str = "NotePane || CodePane || ChatPane";
/// A chat's timeline, not its composer (whose normal mode has its own
/// `j`, `k`, `gg`, `G` and `yy`; docs/keymaps.md → Chat).
const CHAT_TIMELINE: &str = "ChatPane && !NotolibraEditor";
/// The chat list's rows, not its search field.
const CHAT_LIST_ROWS: &str = "ChatList && !Input";
const EPUB: Option<&str> = Some("EpubPane");
/// The reader's page, with no drawer or settings open (they take `j` `k`,
/// `gg` `G` and the arrows: `epub::panel_keys`).
const EPUB_PAGE: Option<&str> = Some("EpubPane && !EpubPanel");
const EPUB_DRAWER: Option<&str> = Some("EpubPane && EpubDrawer");
const EPUB_SETTINGS: Option<&str> = Some("EpubPane && EpubSettings");
/// The Books library (`epub::books_keys`).
const BOOKS: Option<&str> = Some("BooksPane");
/// A note's own editor (and every note box), not the chat composer's:
/// there ⌥↑ edits the last queued message and ⌥⌘[ ⌥⌘] switch chats.
const NOTE_EDIT: Option<&str> = Some("NotolibraEditor && !ChatPane");
const NOTE_EDIT_NORMAL: &str = "NotolibraEditor && !ChatPane && vim_mode == normal";
const NOTE_EDIT_VISUAL: &str = "NotolibraEditor && !ChatPane && vim_mode == visual";
/// Reading view in Vim mode: no engine, so the layer's keys scroll it.
const READING: Option<&str> = Some("NotolibraEditor && vim_mode == read");
const TASKS: Option<&str> = Some("TasksPane");
/// Learn's page, off its text boxes and its tutor's chat, while no hints
/// show (`LearnHints`: then every letter is the hints').
const LEARN_PAGE: Option<&str> = Some("LearnPane && !LearnHints && !NotolibraEditor && !CodeEditor && !ChatPane");
/// A Learn answer box (not the tutor's composer) in Vim's normal mode.
const LEARN_BOX_NORMAL: &str = "LearnPane > NotolibraEditor && vim_mode == normal";
/// The lesson's map filling Learn (its `h` `l` pan; elsewhere `h` is an
/// assignment's Hand in).
const LEARN_MAP: Option<&str> = Some("LearnPane && LearnMap && !NotolibraEditor && !ChatPane");
const GRAPH_STAGE: Option<&str> = Some("GraphStage");
/// A page with no field focused: ⌘← ⌘→ are history there, and a field's
/// own otherwise (Chromium's text input state sets `PageField`).
/// Panes whose player has a playback speed (`audio::FasterPlayback`).
const MEDIA_SPEED: Option<&str> = Some("BrowserPane || LibraryViewer");
const PAGE_NOT_IN_FIELD: Option<&str> = Some("BrowserPane && !PageField");

/// The names which-key shows for Vim prefixes (`space w` → panes), after
/// LazyVim's groups (docs/research/keymaps.md §5.12). Their members come
/// from the actions' keys; a prefix with no members here shows nothing.
/// An applet's own menu is `space e` in its context (see docs/keymaps.md →
/// For stage 3b).
pub fn vim_groups() -> Vec<(&'static str, &'static str)> {
    // Placed by reach (Macklin, November 3, 2026): Space is under the left
    // thumb; the most used groups and actions are on the home row, less
    // used ones on the top row, the rarest further away.
    vec![
        ("space a", "AI and chat"),
        ("space d", "tabs"),
        ("space e", "this pane"),
        ("space f", "find"),
        ("space g", "go to an applet"),
        ("space n", "notes"),
        ("space q", "quit"),
        ("space r", "code"),
        ("space s", "search"),
        ("space t", "workspaces"),
        ("space t m", "move tab to workspace"),
        ("space u", "toggles and all audio"),
        ("space w", "panes"),
        ("ctrl-w", "panes"),
        ("g", "go to"),
        ("[", "previous"),
        ("]", "next"),
        ("z", "folds and zoom"),
    ]
}

/// Keys views read in their own key handlers, given back to them.
pub fn releases() -> Vec<Release> {
    vec![
        // The Artboard's PureRef keys (`crates/artboard/src/actions.rs`), read
        // by its canvas: its own command palette (⇧⌘P), Reveal image in
        // Files (⇧⌘O), Same height, width, size and scale (⌥⌘ arrows), Row
        // and Column (⌥⇧⌘↑↓). Panes are reached from a board with F6, as
        // from Code, where ⌥⌘↑↓ add cursors.
        Release {
            context: "Artboard",
            keys: &[
                "cmd-shift-p",
                "cmd-shift-o",
                "cmd-alt-left",
                "cmd-alt-right",
                "cmd-alt-up",
                "cmd-alt-down",
                "cmd-alt-shift-up",
                "cmd-alt-shift-down",
            ],
            why: "the Artboard's own PureRef keys",
        },
    ]
}

/// The registry's actions.
pub fn actions() -> Vec<Action> {
    vec![
        // App.
        a("app::OpenSettings", "appearance::OpenSettings", "Open settings", App, GLOBAL).keys(&["cmd-,"]),
        a("app::Quit", "appearance::Quit", "Quit Notolibra", App, GLOBAL).keys(&["cmd-q"]).vim(&["space q q"]),
        a("keymap::ReloadKeymap", "keymap::ReloadKeymap", "Reload keymap", App, GLOBAL),
        a("keymap::OpenKeymapFile", "keymap::OpenKeymapFile", "Open keymap file", App, GLOBAL),
        // Toggle Vim mode has no key, so it can't be hit by accident (§5.1).
        a("keymap::ToggleVimMode", "keymap::ToggleVimMode", "Toggle Vim mode", App, GLOBAL),
        // HIG's ⌘? and Vim's `?`: the keys that work where focus is.
        a("app::KeysHere", "keymap::KeysHere", "Keys for this pane", App, GLOBAL)
            .keys(&["cmd-?", "cmd-shift-/"])
            .vim(&["space h", "space s k"])
            .vim_in(VIM_NAV, &["?"]),
        // Vim mode's own commands (`crate::vim_layer`).
        a("vim::CommandLine", "vim_layer::CommandLine", "Command line", App, WORKSPACE).vim_in(VIM_PANES, &[":"]),
        a("vim::ResizeMode", "vim_layer::ResizeMode", "Resize panes with h j k l", Panes, WORKSPACE).vim(&["space w r"]),
        a("vim::EnterText", "vim_layer::EnterText", "Back to the pane’s text", Navigation, Some(TEXT_PANES)).vim(&["i", "a"]).quiet(),
        a("settings::Close", "settings_dialog::CloseSettings", "Close settings", Dialogs, Some("SettingsDialog")).keys(&["escape"]).quiet(),
        a("notes::Save", "note_pane::SaveNote", "Save note", Notes, Some("NotePane")).keys(&["cmd-s"]).vim(&["space f s"]),
        a("artboard::Paste", "artboard::PasteImages", "Paste images", Artboard, Some("Artboard")).keys(&["cmd-v"]).quiet(),
        a("library::Paste", "library::PasteFiles", "Paste files", Library, Some("Library")).keys(&["cmd-v"]).quiet(),
        // Files (`explorer`): Zed's project panel keys in Vim mode.
        a("files::SelectPrevious", "explorer::SelectPrevious", "Select previous", Files, FILES).keys(&["up"]).vim(&["k"]).quiet(),
        a("files::SelectNext", "explorer::SelectNext", "Select next", Files, FILES).keys(&["down"]).vim(&["j"]).quiet(),
        a("files::ExtendPrevious", "explorer::ExtendPrevious", "Extend selection up", Files, FILES)
            .keys(&["shift-up"])
            .vim(&["shift-k"])
            .quiet(),
        a("files::ExtendNext", "explorer::ExtendNext", "Extend selection down", Files, FILES)
            .keys(&["shift-down"])
            .vim(&["shift-j"])
            .quiet(),
        a("files::SelectFirst", "explorer::SelectFirst", "Select first", Files, FILES).keys(&["home"]).vim(&["g g"]).quiet(),
        a("files::SelectLast", "explorer::SelectLast", "Select last", Files, FILES).keys(&["end"]).vim(&["shift-g"]).quiet(),
        a("files::CollapseOrParent", "explorer::CollapseOrParent", "Collapse or go to parent", Files, FILES)
            .keys(&["left"])
            .vim(&["h", "-"])
            .quiet(),
        a("files::ExpandOrChild", "explorer::ExpandOrChild", "Expand or go to child", Files, FILES).keys(&["right"]).quiet(),
        // Vim's `l` opens a file too (netrw, Zed's project panel).
        a("files::OpenOrExpand", "explorer::OpenOrExpand", "Open, or expand a folder", Files, FILES).vim(&["l"]).quiet(),
        a("files::FocusFilter", "explorer::FocusFilter", "Filter files", Files, FILES).vim(&["/"]),
        a("files::NewFolder", "explorer::NewFolder", "New folder", Files, FILES).vim(&["d"]),
        a("files::Open", "explorer::OpenSelected", "Open selected", Files, FILES).keys(&["enter"]).regular(&["space"]),
        // netrw's `v` and `o` (Zed's project panel): a new split beside, or below.
        a("files::OpenSplitRight", "explorer::OpenSplitRight", "Open in a split to the right", Files, FILES).vim(&["v"]),
        a("files::OpenSplitDown", "explorer::OpenSplitDown", "Open in a split below", Files, FILES).vim(&["o"]),
        a("files::SelectAll", "explorer::SelectAllVisible", "Select all visible", Files, FILES).keys(&["cmd-a"]),
        a("files::Rename", "explorer::RenameSelected", "Rename selected", Files, FILES).keys(&["f2"]).vim(&["shift-r"]),
        a("files::Trash", "explorer::TrashSelected", "Move selected to Trash", Files, FILES)
            .keys(&["cmd-backspace", "delete", "backspace"])
            .vim(&["shift-d"]),
        a("files::Cut", "explorer::CutFiles", "Cut files", Files, FILES).keys(&["cmd-x"]),
        a("files::Copy", "explorer::CopyFiles", "Copy files", Files, FILES).keys(&["cmd-c"]).vim(&["y"]),
        a("files::Paste", "explorer::PasteFiles", "Paste files", Files, FILES).keys(&["cmd-v"]).vim(&["p"]),
        a("files::Undo", "explorer::UndoFiles", "Undo file change", Files, FILES).keys(&["cmd-z"]).vim(&["u"]),
        a("files::Redo", "explorer::RedoFiles", "Redo file change", Files, FILES).keys(&["cmd-shift-z", "ctrl-y"]).vim(&["ctrl-r"]),
        a("files::NewNote", "explorer::NewNote", "New note in folder", Files, FILES).keys(&["cmd-n"]).vim(&["%"]),
        a("files::ClearSelection", "explorer::ClearSelection", "Clear selection", Files, FILES).keys(&["escape"]).quiet(),
        // PDF: zathura's keys in Vim mode.
        a("pdf::Find", "pdf_pane::Find", "Find in PDF", Pdf, PDF).keys(&["cmd-f"]).vim(&["/"]),
        a("pdf::Cancel", "pdf_pane::Cancel", "Cancel", Pdf, PDF).keys(&["escape"]).quiet(),
        a("pdf::ZoomIn", "pdf_pane::ZoomIn", "Zoom in", Pdf, PDF).keys(&["cmd-=", "cmd-+"]).vim(&["+", "z i"]),
        a("pdf::ZoomOut", "pdf_pane::ZoomOut", "Zoom out", Pdf, PDF).keys(&["cmd--"]).vim(&["-", "z o"]),
        a("pdf::ZoomReset", "pdf_pane::ZoomReset", "Reset zoom (fit width)", Pdf, PDF).keys(&["cmd-0"]),
        a("pdf::ActualSize", "pdf_pane::ActualSize", "Actual size", Pdf, PDF).vim(&["=", "z 0"]),
        a("pdf::SaveTrace", "pdf_pane::SaveTrace", "Save a rendering trace", Pdf, PDF).keys(&["cmd-alt-shift-z"]),
        a("pdf::NextPage", "pdf_pane::NextPage", "Next page", Pdf, PDF).keys(&["pagedown"]).vim(&["shift-j"]),
        a("pdf::PreviousPage", "pdf_pane::PreviousPage", "Previous page", Pdf, PDF).keys(&["pageup"]).vim(&["shift-k"]),
        a("pdf::Copy", "pdf_pane::Copy", "Copy", Pdf, PDF).keys(&["cmd-c"]).vim(&["y"]).quiet(),
        a("pdf::SelectAll", "pdf_pane::SelectAll", "Select all", Pdf, PDF).keys(&["cmd-a"]).quiet(),
        a("pdf::LineUp", "pdf_pane::LineUp", "Scroll up", Pdf, PDF).keys(&["up"]).vim(&["k"]).quiet(),
        a("pdf::LineDown", "pdf_pane::LineDown", "Scroll down", Pdf, PDF).keys(&["down"]).vim(&["j"]).quiet(),
        a("pdf::ScreenDown", "pdf_pane::ScreenDown", "Screen down", Pdf, PDF).regular(&["space"]).vim(&["ctrl-f", "ctrl-d"]).quiet(),
        a("pdf::ScreenUp", "pdf_pane::ScreenUp", "Screen up", Pdf, PDF).regular(&["shift-space"]).vim(&["ctrl-b", "ctrl-u"]).quiet(),
        // With a count, *N*`gg` and *N*`G` go to page N (zathura).
        a("pdf::Top", "pdf_pane::Top", "Go to the start", Pdf, PDF).keys(&["home"]).vim(&["g g"]),
        a("pdf::Bottom", "pdf_pane::Bottom", "Go to the end", Pdf, PDF).keys(&["end"]).vim(&["shift-g"]),
        // Preview's Go to Page (⌥⌘G): the page balloon's field.
        a("pdf::GoToPage", "pdf_pane::GoToPage", "Go to page", Pdf, PDF).keys(&["cmd-alt-g"]),
        // zathura's `f` and ⇥; `v` selects in the text layer, `y` copies.
        a("pdf::LinkHints", "pdf_pane::LinkHints", "Follow a link by its hint", Pdf, PDF).vim(&["f"]),
        a("pdf::ToggleOutline", "pdf_pane::ToggleOutline", "Show or hide the outline", Pdf, PDF).vim(&["tab"]),
        a("pdf::VisualMode", "pdf_pane::VisualMode", "Select text with the keys", Pdf, PDF).vim(&["v"]),
        a("pdf::ScrollLeft", "pdf_pane::ScrollLeft", "Scroll left", Pdf, PDF).vim(&["h"]).quiet(),
        a("pdf::ScrollRight", "pdf_pane::ScrollRight", "Scroll right", Pdf, PDF).vim(&["l"]).quiet(),
        // zathura's `s` and `a`, and the reader's `Space m` (§5.9).
        a("pdf::FitWidth", "pdf_pane::FitWidth", "Fit width", Pdf, PDF).vim(&["s"]),
        a("pdf::FitPage", "pdf_pane::FitPage", "Fit page", Pdf, PDF).vim(&["a"]),
        a("pdf::HighlightSelection", "pdf_pane::HighlightSelection", "Highlight the selection", Pdf, PDF).vim(&["space e h"]),
        a("pdf::ToggleDark", "pdf_pane::ToggleDark", "Dark pages on or off", Pdf, PDF).vim(&["space e c"]),
        a("pdf::ToggleDualPage", "pdf_pane::ToggleDualPage", "Two pages side by side", Pdf, PDF).vim(&["space e d"]),
        a("pdf::ToggleSidebar", "pdf_pane::ToggleSidebar", "Show or hide the sidebar", Pdf, PDF).vim(&["space e t"]),
        a("pdf::Rotate", "pdf_pane::Rotate", "Rotate pages", Pdf, PDF).vim(&["space e r"]),
        // EPUB: pages turn, so `j` `k` turn them as `J` `K` do (zathura).
        a("epub::NextPage", "epub_pane::NextPage", "Next page", Books, EPUB_PAGE).vim(&["shift-j", "j"]).quiet(),
        a("epub::PreviousPage", "epub_pane::PreviousPage", "Previous page", Books, EPUB_PAGE).vim(&["shift-k", "k"]).quiet(),
        a("epub::NextChapter", "epub_pane::NextChapter", "Next chapter", Books, EPUB).vim(&["] ]"]),
        a("epub::PreviousChapter", "epub_pane::PreviousChapter", "Previous chapter", Books, EPUB).vim(&["[ ["]),
        // With a count, *N*`gg` and *N*`G` go to the chapter's page N.
        a("epub::Start", "epub_pane::BookStart", "Go to the start", Books, EPUB_PAGE).keys(&["home"]).vim(&["g g"]),
        a("epub::End", "epub_pane::BookEnd", "Go to the end", Books, EPUB_PAGE).keys(&["end"]).vim(&["shift-g"]),
        a("epub::GoToPage", "epub_pane::GoToPage", "Go to page", Books, EPUB).keys(&["cmd-alt-g"]),
        // ⌘D bookmarks, as in a browser.
        a("epub::ToggleBookmark", "epub_pane::ToggleBookmark", "Bookmark this page", Books, EPUB).keys(&["cmd-d"]).vim(&["space e b"]),
        a("epub::ShowContents", "epub_pane::ShowContents", "Show or hide the contents", Books, EPUB)
            .regular(&["tab"])
            .vim(&["tab", "space e t"]),
        // Find in the book and the text size (`epub::vim`), as in a PDF.
        a("epub::Find", "epub_pane::Find", "Find in book", Books, EPUB).keys(&["cmd-f"]).vim(&["/"]),
        a("epub::FindNext", "epub_pane::FindNext", "Find next in book", Books, EPUB).keys(&["cmd-g"]).vim(&["n"]),
        a("epub::FindPrevious", "epub_pane::FindPrevious", "Find previous in book", Books, EPUB).keys(&["cmd-shift-g"]).vim(&["shift-n"]),
        a("epub::ZoomIn", "epub_pane::ZoomIn", "Larger text", Books, EPUB).keys(&["cmd-=", "cmd-+"]).vim(&["z i"]),
        a("epub::ZoomOut", "epub_pane::ZoomOut", "Smaller text", Books, EPUB).keys(&["cmd--"]).vim(&["z o"]),
        a("epub::ZoomReset", "epub_pane::ZoomReset", "Default text size", Books, EPUB).keys(&["cmd-0"]).vim(&["z 0"]),
        a("epub::ShowNotes", "epub_pane::ShowNotes", "Show or hide the notes", Books, EPUB).vim(&["space e n"]),
        a("epub::Settings", "epub_pane::ToggleSettings", "Reader settings", Books, EPUB).vim(&["space e ,"]),
        a("epub::ReadAloud", "epub_pane::ReadAloud", "Read aloud from this page, or stop", Books, EPUB).vim(&["space e r"]),
        a("epub::OpenHighlightsNote", "epub_pane::OpenHighlightsNote", "Open this book’s highlights note", Books, EPUB).vim(&["space e h"]),
        a("epub::Hints", "epub_pane::Hints", "Click a control or link by its hint", Books, EPUB).vim(&["f"]),
        // The drawer (contents, bookmarks, notes) and settings by keyboard (`epub::panel_keys`).
        a("epub::DrawerDown", "epub_pane::DrawerDown", "Next row", Books, EPUB_DRAWER).keys(&["down"]).vim(&["j"]).quiet(),
        a("epub::DrawerUp", "epub_pane::DrawerUp", "Previous row", Books, EPUB_DRAWER).keys(&["up"]).vim(&["k"]).quiet(),
        a("epub::DrawerFirst", "epub_pane::DrawerFirst", "First row", Books, EPUB_DRAWER).keys(&["home"]).vim(&["g g"]).quiet(),
        a("epub::DrawerLast", "epub_pane::DrawerLast", "Last row", Books, EPUB_DRAWER).keys(&["end"]).vim(&["shift-g"]).quiet(),
        a("epub::DrawerOpen", "epub_pane::DrawerOpen", "Go to the row’s place", Books, EPUB_DRAWER)
            .keys(&["enter"])
            .regular(&["space"])
            .quiet(),
        a("epub::DrawerNextTab", "epub_pane::DrawerNextTab", "Next sidebar tab", Books, EPUB_DRAWER).keys(&["right"]).vim(&["l"]).quiet(),
        a("epub::DrawerPreviousTab", "epub_pane::DrawerPreviousTab", "Previous sidebar tab", Books, EPUB_DRAWER)
            .keys(&["left"])
            .vim(&["h"])
            .quiet(),
        a("epub::DrawerRemove", "epub_pane::DrawerRemove", "Remove the bookmark", Books, EPUB_DRAWER)
            .keys(&["backspace", "delete"])
            .vim(&["shift-d"])
            .quiet(),
        a("epub::DrawerShowInNote", "epub_pane::DrawerShowInNote", "Show the row in its note", Books, EPUB_DRAWER)
            .keys(&["cmd-enter"])
            .vim(&["o"])
            .quiet(),
        a("epub::SettingDown", "epub_pane::SettingDown", "Next setting", Books, EPUB_SETTINGS).keys(&["down"]).vim(&["j"]).quiet(),
        a("epub::SettingUp", "epub_pane::SettingUp", "Previous setting", Books, EPUB_SETTINGS).keys(&["up"]).vim(&["k"]).quiet(),
        a("epub::SettingLess", "epub_pane::SettingLess", "Less, or the previous choice", Books, EPUB_SETTINGS)
            .keys(&["left"])
            .vim(&["h"])
            .quiet(),
        a("epub::SettingMore", "epub_pane::SettingMore", "More, or the next choice", Books, EPUB_SETTINGS)
            .keys(&["right"])
            .vim(&["l"])
            .quiet(),
        a("epub::SettingPress", "epub_pane::SettingPress", "Switch or press the setting", Books, EPUB_SETTINGS)
            .keys(&["enter"])
            .regular(&["space"])
            .quiet(),
        // The Books library (`epub::books_keys`): a cursor over the shelf, ⇥ to the folders.
        a("books::Left", "books_pane::MoveLeft", "Move left", Books, BOOKS).keys(&["left"]).vim(&["h"]).quiet(),
        a("books::Right", "books_pane::MoveRight", "Move right", Books, BOOKS).keys(&["right"]).vim(&["l"]).quiet(),
        a("books::Up", "books_pane::MoveUp", "Move up", Books, BOOKS).keys(&["up"]).vim(&["k"]).quiet(),
        a("books::Down", "books_pane::MoveDown", "Move down", Books, BOOKS).keys(&["down"]).vim(&["j"]).quiet(),
        a("books::First", "books_pane::MoveFirst", "First item", Books, BOOKS).keys(&["home"]).vim(&["g g"]).quiet(),
        a("books::Last", "books_pane::MoveLast", "Last item", Books, BOOKS).keys(&["end"]).vim(&["shift-g"]).quiet(),
        a("books::Open", "books_pane::Open", "Open the book or folder", Books, BOOKS).keys(&["enter"]).regular(&["space"]).quiet(),
        // ⇧↵ as ⇧-click: beside.
        a("books::OpenBeside", "books_pane::OpenBeside", "Open the book in a split to the right", Books, BOOKS)
            .keys(&["shift-enter"])
            .vim(&["v"]),
        a("books::Parent", "books_pane::Parent", "Go to the folder above", Books, BOOKS).keys(&["cmd-up"]).vim(&["-"]),
        a("books::NextPage", "books_pane::NextPage", "Next page of books", Books, BOOKS).keys(&["pagedown"]).vim(&["ctrl-f"]).quiet(),
        a("books::PreviousPage", "books_pane::PreviousPage", "Previous page of books", Books, BOOKS)
            .keys(&["pageup"])
            .vim(&["ctrl-b"])
            .quiet(),
        a("books::Search", "books_pane::FocusSearch", "Search books", Books, BOOKS).keys(&["cmd-f"]).vim(&["/"]),
        a("books::GoToFolder", "books_pane::GoToFolder", "Go to folder", Books, BOOKS).vim(&["space e g"]),
        a("books::SwitchSide", "books_pane::SwitchSide", "Move between the books and the folders", Books, BOOKS).keys(&["tab"]).quiet(),
        a("books::Back", "books_pane::Back", "Leave the folders, or clear the search", Books, BOOKS).keys(&["escape"]).quiet(),
        a("books::CycleOrder", "books_pane::CycleOrder", "Order books by recent, title or added", Books, BOOKS).vim(&["space e o"]),
        a("books::ToggleLayout", "books_pane::ToggleLayout", "Books as a grid or a list", Books, BOOKS).vim(&["space e l"]),
        a("books::ToggleNested", "books_pane::ToggleNested", "Show books in subfolders", Books, BOOKS).vim(&["space e s"]),
        a("books::ToggleFolders", "books_pane::ToggleFolders", "Show or hide the folders", Books, BOOKS).vim(&["space e t"]),
        a("books::Hints", "books_pane::Hints", "Click a control by its hint", Books, BOOKS).vim(&["f"]),
        // Panes (`workspace`): Ghostty's keys (§5.2, Q9).
        a("pane::SplitRight", "pane_workspace::SplitRight", "Split right", Panes, WORKSPACE).keys(&["cmd-\\"]).vim(&[
            "ctrl-w v",
            "space w v",
            "space |",
        ]),
        // Shift with a symbol arrives as the shifted symbol: ⇧⌘\ is ⌘|.
        a("pane::SplitDown", "pane_workspace::SplitDown", "Split down", Panes, WORKSPACE).keys(&["cmd-|"]).vim(&[
            "ctrl-w s",
            "space w s",
            "space -",
        ]),
        a("pane::ToggleMaximize", "pane_workspace::ToggleMaximize", "Maximize or restore pane", Panes, WORKSPACE)
            .keys(&["cmd-shift-m"])
            .vim(&["ctrl-w _", "ctrl-w z", "ctrl-w o", "space w m", "space w o"]),
        // Float the active tab, or dock the active floating pane (`floats`):
        // Hyprland's `togglefloating` is Super+V.
        a("pane::ToggleFloat", "pane_workspace::ToggleFloat", "Float or dock tab", Tabs, WORKSPACE)
            .keys(&["ctrl-cmd-v"])
            .vim(&["space d f"]),
        a("pane::FocusNext", "pane_workspace::FocusNextGroup", "Focus next pane", Panes, WORKSPACE)
            .keys(&["f6"])
            .vim(&["ctrl-w w", "space w w"]),
        a("pane::FocusPrevious", "pane_workspace::FocusPreviousGroup", "Focus previous pane", Panes, WORKSPACE).keys(&["shift-f6"]).vim(&[
            "ctrl-w p",
            "ctrl-w shift-w",
            "space w p",
            "space w shift-w",
        ]),
        a("pane::CloseTab", "pane_workspace::CloseTab", "Close tab", Tabs, WORKSPACE)
            .keys(&["cmd-w"])
            .vim(&["ctrl-w c", "ctrl-w q", "space d d", "space w c", "space w q"])
            .vim_in(VIM_NAV, &["x"]),
        // Q4: ⇧⌘T, the browsers' Reopen closed tab (Insert template moved).
        a("pane::ReopenClosedTab", "pane_workspace::ReopenClosedTab", "Reopen closed tab", Tabs, WORKSPACE)
            .keys(&["cmd-shift-t"])
            .vim(&["space d u"])
            .vim_in(VIM_NAV, &["shift-x"]),
        // §5.2: the palette's Recently closed scope (`tools::commands`).
        a("palette::RecentlyClosed", "tools::RecentlyClosed", "Recently closed tabs", Tabs, WORKSPACE).vim(&["space d shift-u"]),
        a("pane::KeepOpen", "pane_workspace::KeepOpen", "Keep preview tab open", Tabs, WORKSPACE)
            .keys(&["cmd-shift-enter"])
            .vim(&["space d p"]),
        a("pane::NewTab", "pane_workspace::NewTab", "New tab", Tabs, WORKSPACE)
            .keys(&["cmd-t"])
            .vim(&["space d n", "space g a"])
            .vim_in("BrowserPane", &["t"]),
        // Zen mode (`zen`): Z for Zen; ⌃⌘F is macOS's full screen. Bound
        // everywhere, so View → Zen Mode shows it.
        a("workspace::ToggleZenMode", "pane_workspace::ToggleZenMode", "Toggle Zen mode", Workspace, GLOBAL)
            .keys(&["ctrl-cmd-z"])
            .vim(&["space u z"]),
        // The control centre (the ribbon's bell; `ribbon::control`, November
        // 10, 2026): B for bell, beside Zen's and Edit layout's ⌃⌘ keys.
        a(
            "workspace::ToggleControlCentre",
            "pane_workspace::ToggleControlCentre",
            "Open or close the control centre",
            Workspace,
            WORKSPACE,
        )
        .keys(&["ctrl-cmd-b"])
        .vim(&["space b"]),
        // Audio (`crate::audio`, docs/audio.md → Keys). A pane's volume and
        // mute under `Space v`, and on a page `(` `)` (mpv's 9 and 0,
        // shifted: digits are counts); the master under `Space u`, j down and
        // k up as in Vim. No ⌘ chords: the free ones clash with text,
        // macOS's or window managers' keys, so regular mode has the Audio
        // panel, ⋯ → Volume, the palette, and ⌃M on a page.
        // `Space v` is media mode (`vim_layer`, as `Space w r` is resize
        // mode): j k step the volume, h l the speed, = normal speed, until
        // Escape; m mutes and leaves.
        a("vim::MediaMode", "vim_layer::MediaMode", "Volume and speed mode (j k, h l)", Audio, WORKSPACE).vim(&["space v"]),
        a("audio::PaneVolumeUp", "pane_workspace::PaneVolumeUp", "Pane volume up", Audio, WORKSPACE).vim_in("BrowserPane", &[")"]),
        a("audio::PaneVolumeDown", "pane_workspace::PaneVolumeDown", "Pane volume down", Audio, WORKSPACE).vim_in("BrowserPane", &["("]),
        a("audio::TogglePaneMute", "pane_workspace::TogglePaneMute", "Mute or unmute this pane", Audio, WORKSPACE),
        // Playback speed where the player has one (a page's media, the
        // Library viewer): ⌃. ⌃, in both modes (`<` `>` are the page's
        // seek and the viewer's own speed keys); media mode's h l in Vim mode.
        a("audio::FasterPlayback", "audio::FasterPlayback", "Faster playback", Audio, MEDIA_SPEED).keys(&["ctrl-."]),
        a("audio::SlowerPlayback", "audio::SlowerPlayback", "Slower playback", Audio, MEDIA_SPEED).keys(&["ctrl-,"]),
        a("audio::NormalPlayback", "audio::NormalPlayback", "Normal playback speed", Audio, MEDIA_SPEED).keys(&["ctrl-/"]),
        a("audio::MasterVolumeUp", "pane_workspace::MasterVolumeUp", "Master volume up", Audio, WORKSPACE).vim(&["space u k"]),
        a("audio::MasterVolumeDown", "pane_workspace::MasterVolumeDown", "Master volume down", Audio, WORKSPACE).vim(&["space u j"]),
        a("audio::ToggleMasterMute", "pane_workspace::ToggleMasterMute", "Mute or unmute all audio", Audio, WORKSPACE).vim(&["space u m"]),
        // New notes (`launcher_host`); the Files explorer keeps its own ⌘N.
        a("workspace::NewNote", "pane_workspace::NewNote", "New note", Workspace, WORKSPACE).keys(&["cmd-n"]).vim(&["space n n"]),
        a("workspace::NewNoteOptions", "pane_workspace::NewNoteOptions", "New note with options", Workspace, WORKSPACE)
            .keys(&["cmd-shift-n"])
            .vim(&["space n shift-n"]),
        a("workspace::DailyNote", "pane_workspace::DailyNote", "Open today’s note", Workspace, WORKSPACE)
            .keys(&["cmd-shift-d"])
            .vim(&["space n d"]),
        // Q4: off ⇧⌘T; also `/template` in a note.
        a("workspace::InsertTemplate", "pane_workspace::InsertTemplate", "Insert template", Workspace, WORKSPACE)
            .keys(&["cmd-alt-shift-t"])
            .vim(&["space n t"]),
        // Tabs by position (⌃1–9, second to workspaces' ⌘1–9) and in turn
        // (`switching`); ⇧⌘[ ⇧⌘] everywhere (Q7).
        a("pane::ShowTab1", "pane_workspace::ShowTab1", "Show tab 1", Tabs, WORKSPACE).keys(&["ctrl-1"]).vim_in(VIM_NAV, &["1 g t"]),
        a("pane::ShowTab2", "pane_workspace::ShowTab2", "Show tab 2", Tabs, WORKSPACE).keys(&["ctrl-2"]).vim_in(VIM_NAV, &["2 g t"]),
        a("pane::ShowTab3", "pane_workspace::ShowTab3", "Show tab 3", Tabs, WORKSPACE).keys(&["ctrl-3"]).vim_in(VIM_NAV, &["3 g t"]),
        a("pane::ShowTab4", "pane_workspace::ShowTab4", "Show tab 4", Tabs, WORKSPACE).keys(&["ctrl-4"]).vim_in(VIM_NAV, &["4 g t"]),
        a("pane::ShowTab5", "pane_workspace::ShowTab5", "Show tab 5", Tabs, WORKSPACE).keys(&["ctrl-5"]).vim_in(VIM_NAV, &["5 g t"]),
        a("pane::ShowTab6", "pane_workspace::ShowTab6", "Show tab 6", Tabs, WORKSPACE).keys(&["ctrl-6"]).vim_in(VIM_NAV, &["6 g t"]),
        a("pane::ShowTab7", "pane_workspace::ShowTab7", "Show tab 7", Tabs, WORKSPACE).keys(&["ctrl-7"]).vim_in(VIM_NAV, &["7 g t"]),
        a("pane::ShowTab8", "pane_workspace::ShowTab8", "Show tab 8", Tabs, WORKSPACE).keys(&["ctrl-8"]).vim_in(VIM_NAV, &["8 g t"]),
        a("pane::ShowLastTab", "pane_workspace::ShowLastTab", "Show last tab", Tabs, WORKSPACE).keys(&["ctrl-9"]).vim_in(VIM_NAV, &["g $"]),
        a("pane::AlternateTab", "pane_workspace::AlternateTab", "Last tab", Tabs, WORKSPACE).vim(&["space l"]),
        a("pane::NextTab", "pane_workspace::NextTab", "Next tab", Tabs, WORKSPACE)
            .keys(&["ctrl-tab", "cmd-shift-]", "cmd-}"])
            .vim(&["space j"])
            .vim_in(VIM_NAV, &["g t", "] b"]),
        a("pane::PreviousTab", "pane_workspace::PreviousTab", "Previous tab", Tabs, WORKSPACE)
            .keys(&["ctrl-shift-tab", "cmd-shift-[", "cmd-{"])
            .vim(&["space k"])
            .vim_in(VIM_NAV, &["g shift-t", "[ b"]),
        // Directional panes (`pane_keys`): ⌥⌘ arrows focus (Ghostty's
        // goto_split), ⌥⇧⌘ swap (the WMs' "add ⇧ to move"), ⌃⌘ resize.
        a("pane::FocusLeft", "pane_workspace::FocusLeft", "Focus pane left", Panes, WORKSPACE).keys(&["cmd-alt-left"]).vim(&[
            "ctrl-h",
            "ctrl-w h",
            "space w h",
        ]),
        a("pane::FocusRight", "pane_workspace::FocusRight", "Focus pane right", Panes, WORKSPACE).keys(&["cmd-alt-right"]).vim(&[
            "ctrl-l",
            "ctrl-w l",
            "space w l",
        ]),
        a("pane::FocusUp", "pane_workspace::FocusUp", "Focus pane up", Panes, WORKSPACE).keys(&["cmd-alt-up"]).vim(&[
            "ctrl-k",
            "ctrl-w k",
            "space w k",
        ]),
        a("pane::FocusDown", "pane_workspace::FocusDown", "Focus pane down", Panes, WORKSPACE).keys(&["cmd-alt-down"]).vim(&[
            "ctrl-j",
            "ctrl-w j",
            "space w j",
        ]),
        a("pane::SwapLeft", "pane_workspace::SwapLeft", "Swap pane left", Panes, WORKSPACE)
            .keys(&["cmd-alt-shift-left"])
            .vim(&["ctrl-w shift-left", "space w shift-left"]),
        a("pane::SwapRight", "pane_workspace::SwapRight", "Swap pane right", Panes, WORKSPACE)
            .keys(&["cmd-alt-shift-right"])
            .vim(&["ctrl-w shift-right", "space w shift-right"]),
        a("pane::SwapNext", "pane_workspace::SwapNext", "Swap with the next pane", Panes, WORKSPACE).vim(&["ctrl-w x", "space w x"]),
        a("pane::SwapUp", "pane_workspace::SwapUp", "Swap pane up", Panes, WORKSPACE).keys(&["cmd-alt-shift-up"]).vim(&["ctrl-w shift-up"]),
        a("pane::SwapDown", "pane_workspace::SwapDown", "Swap pane down", Panes, WORKSPACE)
            .keys(&["cmd-alt-shift-down"])
            .vim(&["ctrl-w shift-down"]),
        a("pane::MoveLeft", "pane_workspace::MovePaneLeft", "Move pane left", Panes, WORKSPACE).vim(&["ctrl-w shift-h", "space w shift-h"]),
        a("pane::MoveRight", "pane_workspace::MovePaneRight", "Move pane right", Panes, WORKSPACE)
            .vim(&["ctrl-w shift-l", "space w shift-l"]),
        a("pane::MoveUp", "pane_workspace::MovePaneUp", "Move pane up", Panes, WORKSPACE).vim(&["ctrl-w shift-k", "space w shift-k"]),
        a("pane::MoveDown", "pane_workspace::MovePaneDown", "Move pane down", Panes, WORKSPACE).vim(&["ctrl-w shift-j", "space w shift-j"]),
        a("pane::Wider", "pane_workspace::Wider", "Make pane wider", Panes, WORKSPACE)
            .keys(&["ctrl-cmd-right"])
            .vim(&["ctrl-w >", "space w >"]),
        a("pane::Narrower", "pane_workspace::Narrower", "Make pane narrower", Panes, WORKSPACE)
            .keys(&["ctrl-cmd-left"])
            .vim(&["ctrl-w <", "space w <"]),
        a("pane::Taller", "pane_workspace::Taller", "Make pane taller", Panes, WORKSPACE)
            .keys(&["ctrl-cmd-down"])
            .vim(&["ctrl-w +", "space w +"]),
        a("pane::Shorter", "pane_workspace::Shorter", "Make pane shorter", Panes, WORKSPACE)
            .keys(&["ctrl-cmd-up"])
            .vim(&["ctrl-w -", "space w -"]),
        // Ghostty's ⌃⌘= (equalize_splits), Vim's ⌃W =.
        a("pane::Equalize", "pane_workspace::Equalize", "Equalize pane sizes", Panes, WORKSPACE)
            .keys(&["ctrl-cmd-="])
            .vim(&["ctrl-w =", "space w ="]),
        // Q9: ⇧⌘W closes the pane, all its tabs (Safari's closes the window).
        a("pane::Close", "pane_workspace::ClosePane", "Close pane", Panes, WORKSPACE).keys(&["cmd-shift-w"]).vim(&["space w d"]),
        a("pane::FloatPane", "pane_workspace::FloatPane", "Float pane", Panes, WORKSPACE).keys(&["cmd-alt-v"]).vim(&["space w f"]),
        a("pane::EditLayout", "pane_workspace::EditLayout", "Edit layout", Panes, WORKSPACE).keys(&["ctrl-cmd-l"]).vim(&["space w e"]),
        a("pane::ResetLayout", "pane_workspace::ResetLayout", "Reset pane arrangement", Panes, WORKSPACE).vim(&["space w shift-r"]),
        a("pane::MoveTabToSplitRight", "pane_workspace::MoveTabToSplitRight", "Move tab to a new split right", Tabs, WORKSPACE)
            .keys(&["cmd-alt-\\"])
            .vim(&["space w shift-v"]),
        a("pane::MoveTabToSplitDown", "pane_workspace::MoveTabToSplitDown", "Move tab to a new split below", Tabs, WORKSPACE)
            .keys(&["cmd-alt-|", "cmd-alt-shift-\\"])
            .vim(&["space w shift-s"]),
        a("pane::MoveTabLeft", "pane_workspace::MoveTabLeft", "Move tab left", Tabs, WORKSPACE)
            .keys(&["ctrl-cmd-{", "ctrl-shift-cmd-["])
            .vim(&["space d <"]),
        a("pane::MoveTabRight", "pane_workspace::MoveTabRight", "Move tab right", Tabs, WORKSPACE)
            .keys(&["ctrl-cmd-}", "ctrl-shift-cmd-]"])
            .vim(&["space d >"]),
        a("pane::CloseOtherTabs", "pane_workspace::CloseOtherTabs", "Close other tabs", Tabs, WORKSPACE).vim(&["space d o"]),
        a("pane::CloseTabsToRight", "pane_workspace::CloseTabsToRight", "Close tabs to the right", Tabs, WORKSPACE).vim(&["space d r"]),
        a("pane::MinimizeTab", "pane_workspace::MinimizeTab", "Minimize tab", Tabs, WORKSPACE).vim(&["space d m"]),
        // History: ⌘[ ⌘] in notes and PDFs (the workspace's interceptor takes
        // them before the editor's indent keys), and in pages (`browser`).
        // Code keeps ⌘[ ⌘] for indent and has VS Code's and Zed's ⌃− ⌃⇧−
        // (`code::history`); the engine passes ⌃O ⌃I on past its jump list.
        a("pane::GoBack", "pane_workspace::GoBack", "Go back", Navigation, WORKSPACE)
            .keys(&["cmd-["])
            .also(Some("CodeEditor"), &["ctrl--"])
            .vim_in(VIM_NAV, &["ctrl-o", "shift-h"]),
        a("pane::GoForward", "pane_workspace::GoForward", "Go forward", Navigation, WORKSPACE)
            .keys(&["cmd-]"])
            .also(Some("CodeEditor"), &["ctrl-_", "ctrl-shift--"])
            .vim_in(VIM_NAV, &["ctrl-i", "shift-l"]),
        // Workspaces (`spaces`): ⌘1–⌘8 by place and ⌘9 the last, a WM's
        // Super+N (Macklin, Nov 4: workspaces come before tabs); ⌃⌥Q and ⌃⌥E
        // (Zen's); ⌃⇧1–9 sends the tab there (Q8; not ⇧⌘N, which macOS takes
        // for screenshots). Bound for the whole window, as the Electron app
        // listens on the window.
        a("workspace::Next", "pane_workspace::NextWorkspace", "Next workspace", Workspace, GLOBAL)
            .keys(&["ctrl-alt-e"])
            .vim(&["space t ]"]),
        a("workspace::Previous", "pane_workspace::PreviousWorkspace", "Previous workspace", Workspace, GLOBAL)
            .keys(&["ctrl-alt-q"])
            .vim(&["space t ["]),
        a("workspace::Show1", "pane_workspace::ShowWorkspace1", "Show workspace 1", Workspace, GLOBAL).keys(&["cmd-1"]).vim(&["space t 1"]),
        a("workspace::Show2", "pane_workspace::ShowWorkspace2", "Show workspace 2", Workspace, GLOBAL).keys(&["cmd-2"]).vim(&["space t 2"]),
        a("workspace::Show3", "pane_workspace::ShowWorkspace3", "Show workspace 3", Workspace, GLOBAL).keys(&["cmd-3"]).vim(&["space t 3"]),
        a("workspace::Show4", "pane_workspace::ShowWorkspace4", "Show workspace 4", Workspace, GLOBAL).keys(&["cmd-4"]).vim(&["space t 4"]),
        a("workspace::Show5", "pane_workspace::ShowWorkspace5", "Show workspace 5", Workspace, GLOBAL).keys(&["cmd-5"]).vim(&["space t 5"]),
        a("workspace::Show6", "pane_workspace::ShowWorkspace6", "Show workspace 6", Workspace, GLOBAL).keys(&["cmd-6"]).vim(&["space t 6"]),
        a("workspace::Show7", "pane_workspace::ShowWorkspace7", "Show workspace 7", Workspace, GLOBAL).keys(&["cmd-7"]).vim(&["space t 7"]),
        a("workspace::Show8", "pane_workspace::ShowWorkspace8", "Show workspace 8", Workspace, GLOBAL).keys(&["cmd-8"]).vim(&["space t 8"]),
        a("workspace::ShowLast", "pane_workspace::ShowLastWorkspace", "Show last workspace", Workspace, GLOBAL)
            .keys(&["cmd-9"])
            .vim(&["space t 9"]),
        a("workspace::MoveTabTo1", "pane_workspace::MoveTabToWorkspace1", "Move tab to workspace 1", Workspace, GLOBAL)
            .keys(&["ctrl-shift-1", "ctrl-!"])
            .vim(&["space t m 1"]),
        a("workspace::MoveTabTo2", "pane_workspace::MoveTabToWorkspace2", "Move tab to workspace 2", Workspace, GLOBAL)
            .keys(&["ctrl-shift-2", "ctrl-@"])
            .vim(&["space t m 2"]),
        a("workspace::MoveTabTo3", "pane_workspace::MoveTabToWorkspace3", "Move tab to workspace 3", Workspace, GLOBAL)
            .keys(&["ctrl-shift-3", "ctrl-#"])
            .vim(&["space t m 3"]),
        a("workspace::MoveTabTo4", "pane_workspace::MoveTabToWorkspace4", "Move tab to workspace 4", Workspace, GLOBAL)
            .keys(&["ctrl-shift-4", "ctrl-$"])
            .vim(&["space t m 4"]),
        a("workspace::MoveTabTo5", "pane_workspace::MoveTabToWorkspace5", "Move tab to workspace 5", Workspace, GLOBAL)
            .keys(&["ctrl-shift-5", "ctrl-%"])
            .vim(&["space t m 5"]),
        a("workspace::MoveTabTo6", "pane_workspace::MoveTabToWorkspace6", "Move tab to workspace 6", Workspace, GLOBAL)
            .keys(&["ctrl-shift-6", "ctrl-^"])
            .vim(&["space t m 6"]),
        a("workspace::MoveTabTo7", "pane_workspace::MoveTabToWorkspace7", "Move tab to workspace 7", Workspace, GLOBAL)
            .keys(&["ctrl-shift-7", "ctrl-&"])
            .vim(&["space t m 7"]),
        a("workspace::MoveTabTo8", "pane_workspace::MoveTabToWorkspace8", "Move tab to workspace 8", Workspace, GLOBAL)
            .keys(&["ctrl-shift-8", "ctrl-*"])
            .vim(&["space t m 8"]),
        a("workspace::MoveTabToLast", "pane_workspace::MoveTabToLastWorkspace", "Move tab to the last workspace", Workspace, GLOBAL)
            .keys(&["ctrl-shift-9", "ctrl-("])
            .vim(&["space t m 9"]),
        // Opening applets from the leader (§5.12's `<l>e`, `<l>o`, `<l>s`, `<l>f`).
        a("workspace::OpenFiles", "pane_workspace::OpenFiles", "Open Files", Workspace, WORKSPACE).vim(&["space f e"]),
        // Vimium's `O` in a page: the address bar, for a new tab.
        a("workspace::OpenWebPage", "pane_workspace::OpenWebPage", "Open a web page", Workspace, WORKSPACE)
            .vim(&["space g b"])
            .vim_in("BrowserPane", &["shift-o"]),
        a("workspace::OpenCalendar", "pane_workspace::OpenCalendar", "Open Calendar", Workspace, WORKSPACE).vim(&["space g c"]),
        a("workspace::OpenTerminal", "pane_workspace::OpenTerminal", "Open a terminal", Workspace, WORKSPACE).vim(&["space g t"]),
        a("workspace::OpenCode", "pane_workspace::OpenCode", "Open Code", Workspace, WORKSPACE).vim(&["space g v"]),
        a("workspace::OpenGraph", "pane_workspace::OpenGraph", "Open the vault graph", Workspace, WORKSPACE).vim(&["space g g"]),
        a("workspace::OpenTasks", "pane_workspace::OpenTasks", "Open Tasks", Workspace, WORKSPACE).vim(&["space g shift-t"]),
        a("workspace::OpenFeeds", "pane_workspace::OpenFeeds", "Open Feeds", Workspace, WORKSPACE).vim(&["space g f"]),
        a("workspace::OpenLearn", "pane_workspace::OpenLearn", "Open Learn", Workspace, WORKSPACE).vim(&["space g l"]),
        a("workspace::OpenChat", "pane_workspace::OpenChat", "Open Chat", Workspace, WORKSPACE).vim(&["space g shift-c"]),
        a("workspace::OpenSearch", "pane_workspace::OpenSearch", "Search the vault", Workspace, WORKSPACE).vim(&["space s g"]),
        a("workspace::OpenOutline", "pane_workspace::OpenOutline", "Open Outline", Workspace, WORKSPACE).vim(&["space s s"]),
        a("workspace::OpenRecent", "pane_workspace::OpenRecent", "Open recent files", Workspace, WORKSPACE).vim(&["space f r"]),
        a("workspace::OpenBookmarks", "pane_workspace::OpenBookmarks", "Open bookmarks", Workspace, WORKSPACE).vim(&["space f b"]),
        // The new-note dialog.
        a("new_note::Cancel", "creation_dialog::CancelCreation", "Cancel", Dialogs, Some("CreationDialog")).keys(&["escape"]).quiet(),
        a("new_note::Create", "creation_dialog::SubmitCreation", "Create", Dialogs, Some("CreationDialog")).keys(&["enter"]).quiet(),
        // The Applets launcher.
        a("launcher::Left", "launcher::GridLeft", "Move left", Launcher, LAUNCHER_GRID).keys(&["left"]).vim(&["h"]).quiet(),
        a("launcher::Right", "launcher::GridRight", "Move right", Launcher, LAUNCHER_GRID).keys(&["right"]).vim(&["l"]).quiet(),
        a("launcher::Up", "launcher::GridUp", "Move up", Launcher, LAUNCHER_GRID).keys(&["up"]).vim(&["k"]).quiet(),
        a("launcher::Down", "launcher::GridDown", "Move down", Launcher, LAUNCHER_GRID).keys(&["down"]).vim(&["j"]).quiet(),
        a("launcher::First", "launcher::GridHome", "First applet", Launcher, LAUNCHER_GRID).keys(&["home"]).quiet(),
        a("launcher::Last", "launcher::GridEnd", "Last applet", Launcher, LAUNCHER_GRID).keys(&["end"]).quiet(),
        a("launcher::Activate", "launcher::Activate", "Open applet", Launcher, LAUNCHER_BUTTON)
            .keys(&["enter"])
            .regular(&["space"])
            .quiet(),
        a("launcher::NextControl", "launcher::NextControl", "Next control", Launcher, LAUNCHER).keys(&["tab"]).quiet(),
        a("launcher::FocusSearch", "launcher::FocusSearch", "Search applets", Launcher, LAUNCHER).vim(&["/"]).quiet(),
        a("launcher::PreviousControl", "launcher::PreviousControl", "Previous control", Launcher, LAUNCHER).keys(&["shift-tab"]).quiet(),
        // The palette (`tools::palette`): ⌘K stays search everything; ⌘P and
        // ⇧⌘P open Commands and ⌘O Quick open (Q3).
        a("palette::Open", "tools::SearchNotes", "Search everything", Palette, GLOBAL).keys(&["cmd-k"]).vim(&["space /"]),
        a("palette::OpenTabs", "tools::SearchTabs", "Search open tabs", Palette, GLOBAL).keys(&["cmd-shift-k"]).vim(&["space ,"]),
        a("palette::Commands", "tools::OpenCommands", "Commands", Palette, GLOBAL).keys(&["cmd-p", "cmd-shift-p"]).vim(&["space ;"]),
        a("palette::QuickOpen", "tools::QuickOpen", "Quick open notes and files", Palette, GLOBAL)
            .keys(&["cmd-o"])
            .vim(&["space space", "space f f"]),
        a("palette::NextKind", "tools::NextKind", "Next kind or scope", Palette, PALETTE).keys(&["tab"]).quiet(),
        a("palette::PreviousKind", "tools::PreviousKind", "Previous kind or scope", Palette, PALETTE).keys(&["shift-tab"]).quiet(),
        a("palette::OpenResult1", "tools::OpenResult1", "Open result 1", Palette, PALETTE).keys(&["cmd-1"]).quiet(),
        a("palette::OpenResult2", "tools::OpenResult2", "Open result 2", Palette, PALETTE).keys(&["cmd-2"]).quiet(),
        a("palette::OpenResult3", "tools::OpenResult3", "Open result 3", Palette, PALETTE).keys(&["cmd-3"]).quiet(),
        a("palette::OpenResult4", "tools::OpenResult4", "Open result 4", Palette, PALETTE).keys(&["cmd-4"]).quiet(),
        a("palette::OpenResult5", "tools::OpenResult5", "Open result 5", Palette, PALETTE).keys(&["cmd-5"]).quiet(),
        a("palette::OpenResult6", "tools::OpenResult6", "Open result 6", Palette, PALETTE).keys(&["cmd-6"]).quiet(),
        a("palette::OpenResult7", "tools::OpenResult7", "Open result 7", Palette, PALETTE).keys(&["cmd-7"]).quiet(),
        a("palette::OpenResult8", "tools::OpenResult8", "Open result 8", Palette, PALETTE).keys(&["cmd-8"]).quiet(),
        a("palette::OpenResult9", "tools::OpenResult9", "Open result 9", Palette, PALETTE).keys(&["cmd-9"]).quiet(),
        // Outline.
        a("outline::Up", "outline::OutlineUp", "Previous heading", Outline, OUTLINE).keys(&["up"]).vim(&["k"]).quiet(),
        a("outline::Down", "outline::OutlineDown", "Next heading", Outline, OUTLINE).keys(&["down"]).vim(&["j"]).quiet(),
        a("outline::First", "outline::OutlineHome", "First heading", Outline, OUTLINE).keys(&["home"]).vim(&["g g"]).quiet(),
        a("outline::Last", "outline::OutlineEnd", "Last heading", Outline, OUTLINE).keys(&["end"]).vim(&["shift-g"]).quiet(),
        a("outline::Collapse", "outline::OutlineLeft", "Collapse or go to parent", Outline, OUTLINE)
            .keys(&["left"])
            .vim(&["h", "z c"])
            .quiet(),
        // netrw's and Zed's `-`.
        a("outline::Parent", "outline::OutlineParent", "Go to the parent heading", Outline, OUTLINE).vim(&["-"]).quiet(),
        a("outline::Expand", "outline::OutlineRight", "Expand", Outline, OUTLINE).keys(&["right"]).vim(&["l", "z o"]).quiet(),
        a("outline::Open", "outline::OutlineEnter", "Go to heading", Outline, OUTLINE).keys(&["enter"]).quiet(),
        a("outline::Show", "outline::OutlineSpace", "Show heading, keeping focus", Outline, OUTLINE).regular(&["space"]).quiet(),
        a("outline::Search", "outline::OutlineSearch", "Filter headings", Outline, OUTLINE).keys(&["/"]),
        // Calendar.
        a("calendar::Left", "calendar::CalendarLeft", "Previous day", Calendar, CALENDAR).keys(&["left"]).vim(&["h"]).quiet(),
        a("calendar::Right", "calendar::CalendarRight", "Next day", Calendar, CALENDAR).keys(&["right"]).vim(&["l"]).quiet(),
        a("calendar::Up", "calendar::CalendarUp", "Previous week", Calendar, CALENDAR).keys(&["up"]).vim(&["k"]).quiet(),
        a("calendar::Down", "calendar::CalendarDown", "Next week", Calendar, CALENDAR).keys(&["down"]).vim(&["j"]).quiet(),
        a("calendar::WeekStart", "calendar::CalendarHome", "Start of the week", Calendar, CALENDAR).keys(&["home"]).quiet(),
        a("calendar::WeekEnd", "calendar::CalendarEnd", "End of the week", Calendar, CALENDAR).keys(&["end"]).quiet(),
        a("calendar::PreviousMonth", "calendar::CalendarPageUp", "Previous month", Calendar, CALENDAR).keys(&["pageup"]).vim(&["shift-h"]),
        a("calendar::NextMonth", "calendar::CalendarPageDown", "Next month", Calendar, CALENDAR).keys(&["pagedown"]).vim(&["shift-l"]),
        a("calendar::Open", "calendar::CalendarOpen", "Open the day’s note", Calendar, CALENDAR)
            .keys(&["enter"])
            .regular(&["space"])
            .quiet(),
        a("calendar::Today", "calendar::CalendarToday", "Go to today", Calendar, CALENDAR).vim(&["t"]),
        // Graph.
        a("graph::NextControl", "graph::NextControl", "Next control", Graph, GRAPH).keys(&["tab"]).quiet(),
        a("graph::PreviousControl", "graph::PreviousControl", "Previous control", Graph, GRAPH).keys(&["shift-tab"]).quiet(),
        a("graph::ListUp", "graph::ListUp", "Previous note", Graph, GRAPH_LIST).keys(&["up"]).vim(&["k"]).quiet(),
        a("graph::ListDown", "graph::ListDown", "Next note", Graph, GRAPH_LIST).keys(&["down"]).vim(&["j"]).quiet(),
        a("graph::ListOpen", "graph::ListOpen", "Open note", Graph, GRAPH_LIST).keys(&["enter"]).quiet(),
        a("graph::ListExplore", "graph::ListExplore", "Explore from note", Graph, GRAPH_LIST).keys(&["shift-enter", "right"]).quiet(),
        a("graph::ListFirst", "graph::ListHome", "First note", Graph, GRAPH_LIST).keys(&["home"]).vim(&["g g"]).quiet(),
        a("graph::ListLast", "graph::ListEnd", "Last note", Graph, GRAPH_LIST).keys(&["end"]).vim(&["shift-g"]).quiet(),
        a("graph::ListPageUp", "graph::ListPageUp", "Page up", Graph, GRAPH_LIST).keys(&["pageup"]).vim(&["ctrl-u"]).quiet(),
        a("graph::ListPageDown", "graph::ListPageDown", "Page down", Graph, GRAPH_LIST).keys(&["pagedown"]).vim(&["ctrl-d"]).quiet(),
        // The canvas keeps its own arrows, `+ = -` and `0`; Vim adds hjkl.
        a("graph::PanLeft", "graph_stage::PanLeft", "Pan left", Graph, GRAPH_STAGE).vim(&["h"]).quiet(),
        a("graph::PanRight", "graph_stage::PanRight", "Pan right", Graph, GRAPH_STAGE).vim(&["l"]).quiet(),
        a("graph::PanUp", "graph_stage::PanUp", "Pan up", Graph, GRAPH_STAGE).vim(&["k"]).quiet(),
        a("graph::PanDown", "graph_stage::PanDown", "Pan down", Graph, GRAPH_STAGE).vim(&["j"]).quiet(),
        a("graph::NodeHints", "graph_stage::NodeHints", "Open a note by its node’s hint", Graph, GRAPH_STAGE).vim(&["f"]),
        // Vim's zoom prefix too (as the readers' `zi` `zo` `z0`).
        a("graph::ZoomIn", "graph_stage::ZoomIn", "Zoom in", Graph, GRAPH_STAGE).vim(&["z i"]),
        a("graph::ZoomOut", "graph_stage::ZoomOut", "Zoom out", Graph, GRAPH_STAGE).vim(&["z o"]),
        a("graph::Fit", "graph_stage::Fit", "Fit the graph to the pane", Graph, GRAPH_STAGE).vim(&["z 0"]),
        // Tasks: `o` adds a task, as `q` does (§5.11).
        a("tasks::NewTask", "tasks_pane::NewTask", "Add a task", Tasks, TASKS).vim(&["o"]),
        // A task cursor (§5.11): `j` `k`, `x` done, Enter opens.
        a("tasks::CursorDown", "tasks_pane::CursorDown", "Next task", Tasks, TASKS).vim(&["j"]).quiet(),
        a("tasks::CursorUp", "tasks_pane::CursorUp", "Previous task", Tasks, TASKS).vim(&["k"]).quiet(),
        a("tasks::ToggleDone", "tasks_pane::ToggleDone", "Complete or reopen the task", Tasks, TASKS).vim(&["x"]),
        a("tasks::Open", "tasks_pane::OpenAtCursor", "Open the task", Tasks, TASKS).vim(&["enter"]).quiet(),
        // Web pages (`browsing`, `browser_pane`): §5.5, Q5.
        a("import::Close", "import_dialog::CloseImport", "Close import", Dialogs, Some("ImportDialog")).keys(&["escape"]).quiet(),
        a("bookmarks::NewerPage", "bookmarks_browser::NewerPage", "Newer bookmarks", Browser, Some("BookmarksBrowser"))
            .keys(&["left"])
            .vim(&["h"])
            .quiet(),
        a("bookmarks::OlderPage", "bookmarks_browser::OlderPage", "Older bookmarks", Browser, Some("BookmarksBrowser"))
            .keys(&["right"])
            .vim(&["l"])
            .quiet(),
        // Tab and Shift-Tab go to the page (its next field) before the
        // window's own Tab does.
        a("browser::PageTab", "browser_pane::PageTab", "Tab in page", Browser, BROWSER).keys(&["tab"]).quiet(),
        a("browser::PageBacktab", "browser_pane::PageBacktab", "Shift-Tab in page", Browser, BROWSER).keys(&["shift-tab"]).quiet(),
        a("browser::SavePage", "browser_pane::SavePage", "Save page as note", Browser, BROWSER).keys(&["cmd-shift-s"]).vim(&["space e s"]),
        a("browser::FocusAddressBar", "browser_pane::FocusAddressBar", "Focus the address bar", Browser, BROWSER)
            .keys(&["cmd-l"])
            .vim(&["o", "g e"]),
        // ⌘← ⌘→ (Safari, Chrome) only while no field in the page has focus.
        a("browser::Back", "browser_pane::Back", "Back", Browser, BROWSER)
            .keys(&["cmd-["])
            .also(PAGE_NOT_IN_FIELD, &["cmd-left"])
            .vim(&["shift-h", "ctrl-o"]),
        a("browser::Forward", "browser_pane::Forward", "Forward", Browser, BROWSER)
            .keys(&["cmd-]"])
            .also(PAGE_NOT_IN_FIELD, &["cmd-right"])
            .vim(&["shift-l", "ctrl-i"]),
        a("browser::Reload", "browser_pane::Reload", "Reload page", Browser, BROWSER).keys(&["cmd-r"]).vim(&["r"]),
        a("browser::HardReload", "browser_pane::HardReload", "Reload, bypassing the cache", Browser, BROWSER)
            .keys(&["cmd-shift-r"])
            .vim(&["shift-r"]),
        // HIG's ⌘. (Safari's Stop), Vim's ⌃C.
        a("browser::Stop", "browser_pane::StopLoading", "Stop loading", Browser, BROWSER).keys(&["cmd-."]).vim(&["ctrl-c"]),
        a("browser::MarkArea", "browser_pane::MarkArea", "Mark an area for the chat or a note", Browser, BROWSER).vim(&["space e m"]),
        a("browser::CapturePageToChat", "browser_pane::CapturePageToChat", "Add a picture of the page to the chat", Browser, BROWSER)
            .keys(&["alt-cmd-shift-l"])
            .vim(&["space a s"]),
        a("browser::Find", "browser_pane::FindInPage", "Find in page", Browser, BROWSER).keys(&["cmd-f"]).vim(&["/"]),
        a("browser::FindNext", "browser_pane::FindNextInPage", "Find next in page", Browser, BROWSER).keys(&["cmd-g"]).vim(&["n"]),
        a("browser::FindPrevious", "browser_pane::FindPreviousInPage", "Find previous in page", Browser, BROWSER)
            .keys(&["cmd-shift-g"])
            .vim(&["shift-n"]),
        a("browser::ZoomIn", "browser_pane::ZoomIn", "Zoom in", Browser, BROWSER).keys(&["cmd-=", "cmd-+"]).vim(&["z i"]),
        a("browser::ZoomOut", "browser_pane::ZoomOut", "Zoom out", Browser, BROWSER).keys(&["cmd--"]).vim(&["z o"]),
        a("browser::ResetZoom", "browser_pane::ResetZoom", "Actual size", Browser, BROWSER).keys(&["cmd-0"]).vim(&["z 0"]),
        a("browser::ShowHistory", "browsing::ShowHistory", "Show browsing history", Browser, GLOBAL)
            .keys(&["cmd-shift-h"])
            .vim(&["space s h"]),
        a("browser::ShowBookmarks", "browsing::ShowBookmarks", "Show web bookmarks", Browser, GLOBAL)
            .keys(&["cmd-shift-o"])
            .vim(&["space s b"]),
        a("browser::Bookmark", "browsing::BookmarkPage", "Bookmark the page", Browser, BROWSER).keys(&["cmd-d"]).vim(&["space e d"]),
        // Vimium's keys in a page's normal mode (`browser_pane::vim`): they
        // never fire while a page field has focus or in passthrough, where
        // the pane's context says `VimText`.
        a("browser::ScrollDown", "browser_pane::ScrollDown", "Scroll down", Browser, BROWSER).vim(&["j"]).quiet(),
        a("browser::ScrollUp", "browser_pane::ScrollUp", "Scroll up", Browser, BROWSER).vim(&["k"]).quiet(),
        a("browser::ScrollLeft", "browser_pane::ScrollLeft", "Scroll left", Browser, BROWSER).vim(&["h"]).quiet(),
        a("browser::ScrollRight", "browser_pane::ScrollRight", "Scroll right", Browser, BROWSER).vim(&["l"]).quiet(),
        a("browser::HalfPageDown", "browser_pane::HalfPageDown", "Half a page down", Browser, BROWSER).vim(&["d", "ctrl-d"]).quiet(),
        a("browser::HalfPageUp", "browser_pane::HalfPageUp", "Half a page up", Browser, BROWSER).vim(&["u", "ctrl-u"]).quiet(),
        a("browser::ScrollToTop", "browser_pane::ScrollToTop", "Scroll to the top", Browser, BROWSER).vim(&["g g"]).quiet(),
        a("browser::ScrollToBottom", "browser_pane::ScrollToBottom", "Scroll to the bottom", Browser, BROWSER).vim(&["shift-g"]).quiet(),
        // A page's media (Space stays the leader on every page). `M` is the
        // pane's mute (docs/audio.md); ⌃M is Firefox's Mute Tab.
        a("browser::MediaPlayPause", "browser_pane::MediaPlayPause", "Play or pause the page's media", Browser, BROWSER).vim(&["m"]),
        a("browser::MediaMute", "browser_pane::MediaMute", "Mute or unmute the page", Browser, BROWSER).keys(&["ctrl-m"]).vim(&["shift-m"]),
        a("browser::SeekBack", "browser_pane::SeekBack", "Seek back 10 seconds", Browser, BROWSER).vim(&["<"]),
        a("browser::SeekForward", "browser_pane::SeekForward", "Seek forward 10 seconds", Browser, BROWSER).vim(&[">"]),
        a("browser::LinkHints", "browser_pane::LinkHints", "Follow a link by its hint", Browser, BROWSER).vim(&["f"]).quiet(),
        a("browser::LinkHintsNewTab", "browser_pane::LinkHintsNewTab", "Open a link in a new tab by its hint", Browser, BROWSER)
            .vim(&["shift-f"])
            .quiet(),
        a("browser::CopyUrl", "browser_pane::CopyUrl", "Copy the page’s address", Browser, BROWSER).vim(&["y y"]),
        a("browser::OpenCopiedUrl", "browser_pane::OpenCopiedUrl", "Open the copied address", Browser, BROWSER).vim(&["p"]),
        a("browser::FocusFirstInput", "browser_pane::FocusFirstInput", "Focus the first field", Browser, BROWSER).vim(&["g i"]),
        a("browser::Passthrough", "browser_pane::Passthrough", "Pass every key to the page until Esc", Browser, BROWSER)
            .vim(&["i"])
            .quiet(),
        // Vimium's `yf`, `ym` (Tridactyl's), `P`, `]]` `[[` and `gu`.
        a("browser::CopyLinkHint", "browser_pane::CopyLinkHint", "Copy a link by its hint", Browser, BROWSER).vim(&["y f"]),
        a("browser::CopyMarkdownLink", "browser_pane::CopyMarkdownLink", "Copy the page as a Markdown link", Browser, BROWSER)
            .vim(&["y m"]),
        a(
            "browser::OpenCopiedUrlInNewTab",
            "browser_pane::OpenCopiedUrlInNewTab",
            "Open the copied address in a new tab",
            Browser,
            BROWSER,
        )
        .vim(&["shift-p"]),
        a("browser::NextPageLink", "browser_pane::NextPageLink", "Next page (its “next” link)", Browser, BROWSER).vim(&["] ]"]),
        a("browser::PreviousPageLink", "browser_pane::PreviousPageLink", "Previous page (its “previous” link)", Browser, BROWSER)
            .vim(&["[ ["]),
        a("browser::UpUrl", "browser_pane::UpUrl", "Up one level of the address", Browser, BROWSER).vim(&["g u"]),
        // Note text (`editor`): CodeMirror's macOS keymap plus the Electron
        // editor's list keys. ⌃↑ ⌃↓ (Page up and down) are gone: macOS
        // takes them for Mission Control.
        a("editor::CharLeft", "note_editor::CharLeft", "Move left", NoteText, NOTE_TEXT).keys(&["left"]).quiet(),
        a("editor::CharRight", "note_editor::CharRight", "Move right", NoteText, NOTE_TEXT).keys(&["right"]).quiet(),
        a("editor::LineUp", "note_editor::LineUp", "Move up", NoteText, NOTE_TEXT).keys(&["up"]).quiet(),
        a("editor::LineDown", "note_editor::LineDown", "Move down", NoteText, NOTE_TEXT).keys(&["down"]).quiet(),
        a("editor::GroupLeft", "note_editor::GroupLeft", "Move a word left", NoteText, NOTE_TEXT).keys(&["alt-left"]).quiet(),
        a("editor::GroupRight", "note_editor::GroupRight", "Move a word right", NoteText, NOTE_TEXT).keys(&["alt-right"]).quiet(),
        a("editor::Home", "note_editor::Home", "Line start", NoteText, NOTE_TEXT).keys(&["cmd-left", "home"]).quiet(),
        a("editor::End", "note_editor::End", "Line end", NoteText, NOTE_TEXT).keys(&["cmd-right", "end"]).quiet(),
        a("editor::LineStart", "note_editor::LineStart", "Paragraph start", NoteText, NOTE_TEXT).keys(&["ctrl-a"]).quiet(),
        a("editor::LineEnd", "note_editor::LineEnd", "Paragraph end", NoteText, NOTE_TEXT).keys(&["ctrl-e"]).quiet(),
        a("editor::DocStart", "note_editor::DocStart", "Start of the note", NoteText, NOTE_TEXT).keys(&["cmd-up", "cmd-home"]).quiet(),
        a("editor::DocEnd", "note_editor::DocEnd", "End of the note", NoteText, NOTE_TEXT).keys(&["cmd-down", "cmd-end"]).quiet(),
        a("editor::PageUp", "note_editor::PageUp", "Page up", NoteText, NOTE_TEXT).keys(&["pageup"]).quiet(),
        a("editor::PageDown", "note_editor::PageDown", "Page down", NoteText, NOTE_TEXT).keys(&["pagedown"]).quiet(),
        a("editor::SelectCharLeft", "note_editor::SelectCharLeft", "Select left", NoteText, NOTE_TEXT).keys(&["shift-left"]).quiet(),
        a("editor::SelectCharRight", "note_editor::SelectCharRight", "Select right", NoteText, NOTE_TEXT).keys(&["shift-right"]).quiet(),
        a("editor::SelectLineUp", "note_editor::SelectLineUp", "Select up", NoteText, NOTE_TEXT).keys(&["shift-up"]).quiet(),
        a("editor::SelectLineDown", "note_editor::SelectLineDown", "Select down", NoteText, NOTE_TEXT).keys(&["shift-down"]).quiet(),
        a("editor::SelectGroupLeft", "note_editor::SelectGroupLeft", "Select a word left", NoteText, NOTE_TEXT)
            .keys(&["alt-shift-left"])
            .quiet(),
        a("editor::SelectGroupRight", "note_editor::SelectGroupRight", "Select a word right", NoteText, NOTE_TEXT)
            .keys(&["alt-shift-right"])
            .quiet(),
        a("editor::SelectHome", "note_editor::SelectHome", "Select to line start", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-left", "shift-home"])
            .quiet(),
        a("editor::SelectEnd", "note_editor::SelectEnd", "Select to line end", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-right", "shift-end"])
            .quiet(),
        a("editor::SelectLineStart", "note_editor::SelectLineStart", "Select to paragraph start", NoteText, NOTE_TEXT)
            .keys(&["ctrl-shift-a"])
            .quiet(),
        a("editor::SelectLineEnd", "note_editor::SelectLineEnd", "Select to paragraph end", NoteText, NOTE_TEXT)
            .keys(&["ctrl-shift-e"])
            .quiet(),
        a("editor::SelectDocStart", "note_editor::SelectDocStart", "Select to the start", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-up"])
            .quiet(),
        a("editor::SelectDocEnd", "note_editor::SelectDocEnd", "Select to the end", NoteText, NOTE_TEXT).keys(&["cmd-shift-down"]).quiet(),
        a("editor::SelectPageUp", "note_editor::SelectPageUp", "Select a page up", NoteText, NOTE_TEXT).keys(&["shift-pageup"]).quiet(),
        a("editor::SelectPageDown", "note_editor::SelectPageDown", "Select a page down", NoteText, NOTE_TEXT)
            .keys(&["shift-pagedown"])
            .quiet(),
        a("editor::SelectAll", "note_editor::SelectAll", "Select all", NoteText, NOTE_TEXT).keys(&["cmd-a"]).quiet(),
        a("editor::SelectLine", "note_editor::SelectLine", "Select line", NoteText, NOTE_TEXT).keys(&["ctrl-l"]),
        a("editor::SimplifySelection", "note_editor::SimplifySelection", "Simplify selection", NoteText, NOTE_TEXT)
            .keys(&["escape"])
            .quiet(),
        a("editor::Backspace", "note_editor::Backspace", "Delete backward", NoteText, NOTE_TEXT)
            .keys(&["backspace", "shift-backspace"])
            .quiet(),
        a("editor::Delete", "note_editor::Delete", "Delete forward", NoteText, NOTE_TEXT).keys(&["delete", "ctrl-d"]).quiet(),
        a("editor::DeleteCharBackward", "note_editor::DeleteCharBackward", "Delete a character backward", NoteText, NOTE_TEXT)
            .keys(&["ctrl-h"])
            .quiet(),
        a("editor::DeleteGroupBackward", "note_editor::DeleteGroupBackward", "Delete a word backward", NoteText, NOTE_TEXT)
            .keys(&["alt-backspace", "ctrl-alt-h"])
            .quiet(),
        a("editor::DeleteGroupForward", "note_editor::DeleteGroupForward", "Delete a word forward", NoteText, NOTE_TEXT)
            .keys(&["alt-delete"])
            .quiet(),
        a("editor::DeleteLineBoundaryBackward", "note_editor::DeleteLineBoundaryBackward", "Delete to line start", NoteText, NOTE_TEXT)
            .keys(&["cmd-backspace"])
            .quiet(),
        a("editor::DeleteLineBoundaryForward", "note_editor::DeleteLineBoundaryForward", "Delete to line end", NoteText, NOTE_TEXT)
            .keys(&["cmd-delete"])
            .quiet(),
        a("editor::DeleteToLineEnd", "note_editor::DeleteToLineEnd", "Delete to paragraph end", NoteText, NOTE_TEXT)
            .keys(&["ctrl-k"])
            .quiet(),
        a("editor::Enter", "note_editor::Enter", "New line or list item", NoteText, NOTE_TEXT).keys(&["enter"]).quiet(),
        a("editor::ShiftEnter", "note_editor::ShiftEnter", "Line break within a list item", NoteText, NOTE_TEXT)
            .keys(&["shift-enter"])
            .quiet(),
        a("editor::InsertBlankLine", "note_editor::InsertBlankLine", "Insert blank line", NoteText, NOTE_TEXT).keys(&["cmd-enter"]),
        a("editor::Tab", "note_editor::Tab", "Indent list item", NoteText, NOTE_TEXT).keys(&["tab"]).quiet(),
        a("editor::ShiftTab", "note_editor::ShiftTab", "Outdent list item", NoteText, NOTE_TEXT).keys(&["shift-tab"]).quiet(),
        // ⌘[ ⌘] indent in other editors (the chat composer); in notes they
        // are history (the workspace's interceptor takes them first).
        a("editor::IndentMore", "note_editor::IndentMore", "Indent more", NoteText, NOTE_TEXT).keys(&["cmd-]"]).vim(&["> >"]),
        a("editor::IndentLess", "note_editor::IndentLess", "Indent less", NoteText, NOTE_TEXT).keys(&["cmd-["]).vim(&["< <"]),
        a("editor::Copy", "note_editor::Copy", "Copy", NoteText, NOTE_TEXT).keys(&["cmd-c"]).quiet(),
        a("editor::CopyBlockEmbed", "note_editor::CopyBlockEmbed", "Copy block embed", NoteText, NOTE_TEXT)
            .keys(&["cmd-e"])
            .vim(&["space e e"]),
        // `blockCommands`' Mod-Shift-B (reference) and Mod-Alt-Shift-B (embed).
        a("editor::ChooseBlockReference", "note_editor::ChooseBlockReference", "Choose block reference", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-b", "ctrl-shift-b"])
            .vim(&["space e r"]),
        a("editor::ChooseBlockEmbed", "note_editor::ChooseBlockEmbed", "Choose block embed", NoteText, NOTE_TEXT)
            .keys(&["cmd-alt-shift-b", "ctrl-alt-shift-b"])
            .vim(&["space e shift-r"]),
        a("editor::SelectNextOccurrence", "note_editor::SelectNextOccurrence", "Select next occurrence", NoteText, NOTE_TEXT)
            .keys(&["cmd-d"]),
        a("editor::SelectAllMatches", "note_editor::SelectSelectionMatches", "Select all occurrences", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-l"]),
        // The same keys while the search panel's fields have focus.
        a("editor::Find", "note_editor::OpenSearch", "Find in note", NoteText, NOTE_TEXT)
            .keys(&["cmd-f"])
            .also(Some("SearchPanel"), &["cmd-f"])
            .vim(&["/"]),
        a("editor::FindNext", "note_editor::FindNext", "Find next", NoteText, NOTE_TEXT)
            .keys(&["cmd-g", "f3"])
            .also(Some("SearchPanel"), &["cmd-g"])
            .vim(&["n"]),
        a("editor::FindPrevious", "note_editor::FindPrevious", "Find previous", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-g", "shift-f3"])
            .also(Some("SearchPanel"), &["cmd-shift-g"])
            .vim(&["shift-n"]),
        a("editor::Cut", "note_editor::Cut", "Cut", NoteText, NOTE_TEXT).keys(&["cmd-x"]).quiet(),
        a("editor::Paste", "note_editor::Paste", "Paste", NoteText, NOTE_TEXT).keys(&["cmd-v"]).quiet(),
        a("editor::Undo", "note_editor::Undo", "Undo", NoteText, NOTE_TEXT).keys(&["cmd-z"]).vim(&["u"]),
        a("editor::Redo", "note_editor::Redo", "Redo", NoteText, NOTE_TEXT).keys(&["cmd-shift-z", "cmd-y"]).vim(&["ctrl-r"]),
        a("editor::UndoSelection", "note_editor::UndoSelection", "Undo selection", NoteText, NOTE_TEXT).keys(&["cmd-u"]),
        a("editor::RedoSelection", "note_editor::RedoSelection", "Redo selection", NoteText, NOTE_TEXT).keys(&["cmd-shift-u"]),
        // Formatting (§5.4): the HIG's ⌘B ⌘I, Google Docs' ⇧⌘X, and Insert
        // link on ⌥⌘K (⌘K is search everything, Q3).
        a("editor::Bold", "note_editor::ToggleBold", "Bold", NoteText, NOTE_TEXT).keys(&["cmd-b"]).vim(&["space e b"]),
        a("editor::Italic", "note_editor::ToggleItalic", "Italic", NoteText, NOTE_TEXT).keys(&["cmd-i"]).vim(&["space e i"]),
        a("editor::Strikethrough", "note_editor::ToggleStrikethrough", "Strikethrough", NoteText, NOTE_TEXT)
            .keys(&["cmd-shift-x"])
            .vim(&["space e s"]),
        a("editor::Highlight", "note_editor::ToggleHighlight", "Highlight", NoteText, NOTE_TEXT).vim(&["space e h"]),
        a("editor::InlineCode", "note_editor::ToggleInlineCode", "Inline code", NoteText, NOTE_TEXT).vim(&["space e c"]),
        a("editor::InsertLink", "note_editor::InsertLink", "Insert link", NoteText, NOTE_TEXT).keys(&["cmd-alt-k"]).vim(&["space e l"]),
        // §5.4's proposed keys, built November 3, 2026 (`editor::line_ops`):
        // Logseq's task toggle on ⌥⌘↵, VS Code's Move line and Fold, and
        // ⌘/ for Obsidian's `%%` comments. Not in the chat composer.
        a("editor::ToggleTask", "note_editor::ToggleTask", "Toggle task", NoteText, NOTE_EDIT).keys(&["cmd-alt-enter"]).vim(&["space e x"]),
        a("editor::MoveLineUp", "note_editor::MoveLineUp", "Move line up", NoteText, NOTE_EDIT).keys(&["alt-up"]).vim(&["[ e"]),
        a("editor::MoveLineDown", "note_editor::MoveLineDown", "Move line down", NoteText, NOTE_EDIT).keys(&["alt-down"]).vim(&["] e"]),
        a("editor::Fold", "note_editor::FoldHere", "Fold", NoteText, NOTE_EDIT).keys(&["cmd-alt-["]).vim(&["z c"]),
        a("editor::Unfold", "note_editor::UnfoldHere", "Unfold", NoteText, NOTE_EDIT).keys(&["cmd-alt-]"]).vim(&["z o"]),
        a("editor::ToggleFold", "note_editor::ToggleFoldHere", "Toggle fold", NoteText, NOTE_EDIT).vim(&["z a"]),
        a("editor::FoldAll", "note_editor::FoldAll", "Fold all", NoteText, NOTE_EDIT)
            .keys(&["cmd-alt-shift-[", "cmd-alt-{"])
            .vim(&["z shift-m"]),
        a("editor::UnfoldAll", "note_editor::UnfoldAll", "Unfold all", NoteText, NOTE_EDIT)
            .keys(&["cmd-alt-shift-]", "cmd-alt-}"])
            .vim(&["z shift-r"]),
        a("editor::ToggleComment", "note_editor::ToggleComment", "Comment", NoteText, NOTE_EDIT)
            .keys(&["cmd-/"])
            .vim_in(NOTE_EDIT_NORMAL, &["g c c"])
            .vim_in(NOTE_EDIT_VISUAL, &["g c"]),
        // Reading view in Vim mode: it has no cursor, so these scroll.
        a("editor::ReadingDown", "note_editor::ReadingDown", "Scroll down", NoteText, READING).vim(&["j", "ctrl-e"]).quiet(),
        a("editor::ReadingUp", "note_editor::ReadingUp", "Scroll up", NoteText, READING).vim(&["k", "ctrl-y"]).quiet(),
        a("editor::ReadingHalfDown", "note_editor::ReadingHalfDown", "Half a page down", NoteText, READING).vim(&["d", "ctrl-d"]).quiet(),
        a("editor::ReadingHalfUp", "note_editor::ReadingHalfUp", "Half a page up", NoteText, READING).vim(&["u", "ctrl-u"]).quiet(),
        a("editor::ReadingTop", "note_editor::ReadingTop", "Top of the note", NoteText, READING).vim(&["g g"]).quiet(),
        a("editor::ReadingBottom", "note_editor::ReadingBottom", "End of the note", NoteText, READING).vim(&["shift-g"]).quiet(),
        // Code (`code::editor`): VS Code's keys. Jump to bracket on ⌃M (Zed,
        // JetBrains) and Delete lines on ⌃⇧K (Sublime Text), so Split down
        // and Open tabs work here too.
        a("code::Left", "code_editor::Left", "Move left", Code, CODE).keys(&["left", "ctrl-b"]).quiet(),
        a("code::Right", "code_editor::Right", "Move right", Code, CODE).keys(&["right", "ctrl-f"]).quiet(),
        a("code::Up", "code_editor::Up", "Move up", Code, CODE).keys(&["up", "ctrl-p"]).quiet(),
        a("code::Down", "code_editor::Down", "Move down", Code, CODE).keys(&["down", "ctrl-n"]).quiet(),
        a("code::WordLeft", "code_editor::WordLeft", "Move a word left", Code, CODE).keys(&["alt-left"]).quiet(),
        a("code::WordRight", "code_editor::WordRight", "Move a word right", Code, CODE).keys(&["alt-right"]).quiet(),
        a("code::PageUp", "code_editor::PageUp", "Page up", Code, CODE).keys(&["pageup"]).quiet(),
        a("code::PageDown", "code_editor::PageDown", "Page down", Code, CODE).keys(&["pagedown"]).quiet(),
        a("code::LineStart", "code_editor::LineStart", "Line start", Code, CODE).keys(&["cmd-left", "home", "ctrl-a"]).quiet(),
        a("code::LineEnd", "code_editor::LineEnd", "Line end", Code, CODE).keys(&["cmd-right", "end", "ctrl-e"]).quiet(),
        a("code::DocumentStart", "code_editor::DocumentStart", "Start of the file", Code, CODE).keys(&["cmd-up", "cmd-home"]).quiet(),
        a("code::DocumentEnd", "code_editor::DocumentEnd", "End of the file", Code, CODE).keys(&["cmd-down", "cmd-end"]).quiet(),
        a("code::SelectLeft", "code_editor::SelectLeft", "Select left", Code, CODE).keys(&["shift-left"]).quiet(),
        a("code::SelectRight", "code_editor::SelectRight", "Select right", Code, CODE).keys(&["shift-right"]).quiet(),
        a("code::SelectUp", "code_editor::SelectUp", "Select up", Code, CODE).keys(&["shift-up"]).quiet(),
        a("code::SelectDown", "code_editor::SelectDown", "Select down", Code, CODE).keys(&["shift-down"]).quiet(),
        a("code::SelectWordLeft", "code_editor::SelectWordLeft", "Select a word left", Code, CODE).keys(&["alt-shift-left"]).quiet(),
        a("code::SelectWordRight", "code_editor::SelectWordRight", "Select a word right", Code, CODE).keys(&["alt-shift-right"]).quiet(),
        a("code::SelectPageUp", "code_editor::SelectPageUp", "Select a page up", Code, CODE).keys(&["shift-pageup"]).quiet(),
        a("code::SelectPageDown", "code_editor::SelectPageDown", "Select a page down", Code, CODE).keys(&["shift-pagedown"]).quiet(),
        a("code::SelectLineStart", "code_editor::SelectLineStart", "Select to line start", Code, CODE)
            .keys(&["cmd-shift-left", "shift-home", "ctrl-shift-a"])
            .quiet(),
        a("code::SelectLineEnd", "code_editor::SelectLineEnd", "Select to line end", Code, CODE)
            .keys(&["cmd-shift-right", "shift-end", "ctrl-shift-e"])
            .quiet(),
        a("code::SelectDocumentStart", "code_editor::SelectDocumentStart", "Select to the start", Code, CODE)
            .keys(&["cmd-shift-up", "cmd-shift-home"])
            .quiet(),
        a("code::SelectDocumentEnd", "code_editor::SelectDocumentEnd", "Select to the end", Code, CODE)
            .keys(&["cmd-shift-down", "cmd-shift-end"])
            .quiet(),
        a("code::SelectAll", "code_editor::SelectAll", "Select all", Code, CODE).keys(&["cmd-a"]).quiet(),
        a("code::DeleteLeft", "code_editor::DeleteLeft", "Delete backward", Code, CODE)
            .keys(&["backspace", "shift-backspace", "ctrl-h"])
            .quiet(),
        a("code::DeleteWordLeft", "code_editor::DeleteWordLeft", "Delete a word backward", Code, CODE).keys(&["alt-backspace"]).quiet(),
        a("code::DeleteRight", "code_editor::DeleteRight", "Delete forward", Code, CODE).keys(&["delete", "ctrl-d"]).quiet(),
        a("code::Newline", "code_editor::Newline", "New line", Code, CODE).keys(&["enter"]).quiet(),
        a("code::Tab", "code_editor::Tab", "Indent or insert a tab", Code, CODE).keys(&["tab"]).quiet(),
        a("code::Outdent", "code_editor::Outdent", "Outdent", Code, CODE).keys(&["shift-tab"]).quiet(),
        // With no cell focused, a notebook undoes and redoes its cells'.
        a("code::Undo", "code_editor::Undo", "Undo", Code, CODE).keys(&["cmd-z"]).also(Some("Notebook"), &["cmd-z"]).vim(&["u"]),
        a("code::Redo", "code_editor::Redo", "Redo", Code, CODE)
            .keys(&["cmd-shift-z", "cmd-y"])
            .also(Some("Notebook"), &["cmd-shift-z"])
            .vim(&["ctrl-r"]),
        // ⌥⌘↑↓ stay Add cursor here (VS Code); the deeper context wins over
        // the workspace's Focus pane up and down (Q9).
        a("code::AddCursorAbove", "code_editor::AddCursorAbove", "Add cursor above", Code, CODE).keys(&["cmd-alt-up"]),
        a("code::AddCursorBelow", "code_editor::AddCursorBelow", "Add cursor below", Code, CODE).keys(&["cmd-alt-down"]),
        a("code::AddNextOccurrence", "code_editor::AddNextOccurrence", "Add next occurrence", Code, CODE).keys(&["cmd-d"]),
        a("code::SingleCursor", "code_editor::SingleCursor", "Single cursor", Code, CODE).keys(&["escape"]).quiet(),
        a("code::Save", "code_editor::Save", "Save file", Code, CODE).keys(&["cmd-s"]).vim(&["space f s"]),
        a("code::GoToDefinition", "code_editor::GoToDefinition", "Go to definition", Code, CODE).keys(&["f12"]).vim(&["g d"]),
        a("code::ToggleLineComment", "code_editor::ToggleLineComment", "Toggle line comment", Code, CODE).keys(&["cmd-/"]).vim(&["g c c"]),
        a("code::MoveLinesUp", "code_editor::MoveLinesUp", "Move lines up", Code, CODE).keys(&["alt-up"]).vim(&["[ e"]),
        a("code::MoveLinesDown", "code_editor::MoveLinesDown", "Move lines down", Code, CODE).keys(&["alt-down"]).vim(&["] e"]),
        a("code::CopyLinesUp", "code_editor::CopyLinesUp", "Copy lines up", Code, CODE).keys(&["alt-shift-up"]),
        a("code::CopyLinesDown", "code_editor::CopyLinesDown", "Copy lines down", Code, CODE).keys(&["alt-shift-down"]),
        a("code::DeleteLines", "code_editor::DeleteLines", "Delete lines", Code, CODE).keys(&["ctrl-shift-k"]).vim(&["d d"]),
        a("code::InsertLineBelow", "code_editor::InsertLineBelow", "Insert line below", Code, CODE).keys(&["cmd-enter"]),
        a("code::Find", "code_editor::Find", "Find in file", Code, CODE).keys(&["cmd-f"]).also(CODE_FIND, &["cmd-f"]).vim(&["/"]),
        a("code::Replace", "code_editor::Replace", "Replace in file", Code, CODE).keys(&["cmd-alt-f"]).also(CODE_FIND, &["cmd-alt-f"]),
        a("code::FindNext", "code_editor::FindNext", "Find next", Code, CODE)
            .keys(&["cmd-g", "f3"])
            .also(CODE_FIND, &["cmd-g", "f3"])
            .vim(&["n"]),
        a("code::FindPrevious", "code_editor::FindPrevious", "Find previous", Code, CODE)
            .keys(&["cmd-shift-g", "shift-f3"])
            .also(CODE_FIND, &["cmd-shift-g", "shift-f3"])
            .vim(&["shift-n"]),
        a("code::FormatDocument", "code_editor::FormatDocument", "Format document", Code, CODE).keys(&["alt-shift-f"]).vim(&["space r f"]),
        a("code::TriggerCompletion", "code_editor::TriggerCompletion", "Show suggestions", Code, CODE).keys(&["ctrl-space"]),
        a("code::TriggerSignatureHelp", "code_editor::TriggerSignatureHelp", "Show signature help", Code, CODE).keys(&["ctrl-shift-space"]),
        a("code::Copy", "code_editor::Copy", "Copy", Code, CODE).keys(&["cmd-c"]).quiet(),
        a("code::Cut", "code_editor::Cut", "Cut", Code, CODE).keys(&["cmd-x"]).quiet(),
        a("code::Paste", "code_editor::Paste", "Paste", Code, CODE).keys(&["cmd-v"]).quiet(),
        a("code::Fold", "code_editor::Fold", "Fold", Code, CODE).keys(&["cmd-alt-["]).vim(&["z c"]),
        a("code::Unfold", "code_editor::Unfold", "Unfold", Code, CODE).keys(&["cmd-alt-]"]).vim(&["z o"]),
        a("code::FoldAll", "code_editor::FoldAll", "Fold all", Code, CODE).keys(&["cmd-alt-shift-[", "cmd-alt-{"]).vim(&["z shift-m"]),
        a("code::UnfoldAll", "code_editor::UnfoldAll", "Unfold all", Code, CODE)
            .keys(&["cmd-alt-shift-]", "cmd-alt-}"])
            .vim(&["z shift-r"]),
        // ⌥-letter keys a macOS window manager may take: kept, and in the
        // Commands palette; Vim mode adds leader forms.
        a("code::ToggleWordWrap", "code_editor::ToggleWordWrap", "Toggle word wrap", Code, CODE).keys(&["alt-z"]).vim(&["space u w"]),
        a("code::ToggleLanguageServers", "code_editor::ToggleLanguageServers", "Toggle language servers", Code, CODE)
            .keys(&["alt-l"])
            .vim(&["space u l"]),
        a("code::NextProblem", "code_editor::NextProblem", "Next problem", Code, CODE).keys(&["f8"]).vim(&["] d"]),
        a("code::PreviousProblem", "code_editor::PreviousProblem", "Previous problem", Code, CODE).keys(&["shift-f8"]).vim(&["[ d"]),
        a("code::UndoSelection", "code_editor::UndoSelection", "Undo selection", Code, CODE).keys(&["cmd-u"]),
        a("code::SelectAllOccurrences", "code_editor::SelectAllOccurrences", "Select all occurrences", Code, CODE).keys(&["cmd-shift-l"]),
        // ⌘[ ⌘] stay indent here (VS Code); back and forward are ⌃− ⌃⇧− there.
        a("code::IndentLines", "code_editor::IndentLines", "Indent lines", Code, CODE).keys(&["cmd-]"]).vim(&[">"]),
        a("code::OutdentLines", "code_editor::OutdentLines", "Outdent lines", Code, CODE).keys(&["cmd-["]).vim(&["<"]),
        a("code::DeleteWordRight", "code_editor::DeleteWordRight", "Delete a word forward", Code, CODE).keys(&["alt-delete"]).quiet(),
        a("code::GoToLine", "code_editor::GoToLine", "Go to line", Code, CODE).keys(&["ctrl-g"]),
        a("code::JoinLines", "code_editor::JoinLines", "Join lines", Code, CODE).keys(&["cmd-j"]).vim(&["shift-j"]),
        a("code::Transpose", "code_editor::Transpose", "Transpose characters", Code, CODE).keys(&["ctrl-t"]),
        a("code::DeleteToLineStart", "code_editor::DeleteToLineStart", "Delete to line start", Code, CODE).keys(&["cmd-backspace"]).quiet(),
        a("code::DeleteToLineEnd", "code_editor::DeleteToLineEnd", "Delete to line end", Code, CODE).keys(&["ctrl-k"]).quiet(),
        a("code::SubwordLeft", "code_editor::SubwordLeft", "Move a subword left", Code, CODE).keys(&["ctrl-alt-left"]).quiet(),
        a("code::SubwordRight", "code_editor::SubwordRight", "Move a subword right", Code, CODE).keys(&["ctrl-alt-right"]).quiet(),
        a("code::SelectSubwordLeft", "code_editor::SelectSubwordLeft", "Select a subword left", Code, CODE)
            .keys(&["ctrl-alt-shift-left"])
            .quiet(),
        a("code::SelectSubwordRight", "code_editor::SelectSubwordRight", "Select a subword right", Code, CODE)
            .keys(&["ctrl-alt-shift-right"])
            .quiet(),
        a("code::JumpToBracket", "code_editor::JumpToBracket", "Jump to bracket", Code, CODE).keys(&["ctrl-m"]).vim(&["%"]),
        a("code::ExpandSelection", "code_editor::ExpandSelection", "Expand selection", Code, CODE).keys(&["ctrl-shift-cmd-right"]),
        a("code::ShrinkSelection", "code_editor::ShrinkSelection", "Shrink selection", Code, CODE).keys(&["ctrl-shift-cmd-left"]),
        a("code::AddCursorsToLineEnds", "code_editor::AddCursorsToLineEnds", "Add cursors to line ends", Code, CODE).keys(&["alt-shift-i"]),
        a("code::SortLines", "code_editor::SortLines", "Sort lines", Code, CODE).keys(&["f5"]),
        a("code::UpperCase", "code_editor::UpperCase", "Upper case", Code, CODE).keys(&["ctrl-shift-u"]),
        a("code::LowerCase", "code_editor::LowerCase", "Lower case", Code, CODE).keys(&["ctrl-shift-l"]),
        // Code's find bar.
        a("code_find::FindPreviousMatch", "code_find::FindPreviousMatch", "Previous match", Code, CODE_FIND).keys(&["shift-enter"]).quiet(),
        a("code_find::ReplaceAll", "code_find::ReplaceAllMatches", "Replace all", Code, CODE_FIND).keys(&["cmd-alt-enter"]),
        a("code_find::ToggleCase", "code_find::ToggleCase", "Match case", Code, CODE_FIND).keys(&["cmd-alt-c"]),
        a("code_find::ToggleWord", "code_find::ToggleWord", "Match whole word", Code, CODE_FIND).keys(&["cmd-alt-w"]),
        a("code_find::ToggleRegex", "code_find::ToggleRegex", "Use regular expression", Code, CODE_FIND).keys(&["cmd-alt-r"]),
        // Notebooks: bound after the code editor's keys, so these win in a cell.
        // Their keys follow JupyterLab 4 and VS Code (docs/code.md → Notebook
        // keys, with the sources): ⌘↵ and ⌃↵ run, ⇧↵ runs and advances, ⌥↵
        // runs and inserts, in a cell and in command mode.
        a("notebook::RunCell", "notebook::RunCell", "Run cell", Notebook, NOTEBOOK_CELL)
            .keys(&["cmd-enter", "ctrl-enter"])
            .also(NB_COMMAND, &["cmd-enter", "ctrl-enter"])
            .vim_in("Notebook", &["space e r"]),
        a("notebook::RunCellAndAdvance", "notebook::RunCellAndAdvance", "Run cell and advance", Notebook, NOTEBOOK_CELL)
            .keys(&["shift-enter"])
            .also(NB_COMMAND, &["shift-enter"]),
        a("notebook::RunCellAndInsert", "notebook::RunCellAndInsert", "Run cell and insert below", Notebook, NOTEBOOK_CELL)
            .keys(&["alt-enter"])
            .also(NB_COMMAND, &["alt-enter"]),
        a("notebook::Save", "notebook::SaveNotebook", "Save notebook", Notebook, NOTEBOOK_CELL)
            .keys(&["cmd-s"])
            .also(Some("Notebook"), &["cmd-s"]),
        // Edit mode and command mode. Escape in a cell (in Vim mode, from its
        // normal mode with nothing pending) is the cell's propagated
        // Escape (`code::SingleCursor`), handled by the notebook.
        a("notebook::EditCell", "notebook::EditCell", "Edit the cell", Notebook, NB_COMMAND).keys(&["enter"]),
        a("notebook::EditCellInsert", "notebook::EditCellInsert", "Edit the cell in insert mode", Notebook, NB_COMMAND).vim(&["i"]),
        a("notebook::EnterCommandMode", "notebook::EnterCommandMode", "Command mode", Notebook, NB_COMMAND).keys(&["escape"]),
        a("notebook::SelectNext", "notebook::SelectNext", "Next cell", Notebook, NB_COMMAND).keys(&["down"]).regular(&["j"]).vim(&["j"]),
        a("notebook::SelectPrevious", "notebook::SelectPrevious", "Previous cell", Notebook, NB_COMMAND)
            .keys(&["up"])
            .regular(&["k"])
            .vim(&["k"]),
        a("notebook::SelectFirst", "notebook::SelectFirst", "First cell", Notebook, NB_COMMAND)
            .keys(&["cmd-up", "home"])
            .regular(&["g g"])
            .vim(&["g g"]),
        a("notebook::SelectLast", "notebook::SelectLast", "Last cell", Notebook, NB_COMMAND)
            .keys(&["cmd-down", "end"])
            .regular(&["shift-g"])
            .vim(&["shift-g"]),
        a("notebook::ExtendDown", "notebook::ExtendDown", "Extend the selection down", Notebook, NB_COMMAND)
            .keys(&["shift-down"])
            .regular(&["shift-j"])
            .vim(&["shift-j"]),
        a("notebook::ExtendUp", "notebook::ExtendUp", "Extend the selection up", Notebook, NB_COMMAND)
            .keys(&["shift-up"])
            .regular(&["shift-k"])
            .vim(&["shift-k"]),
        a("notebook::SelectAllCells", "notebook::SelectAllCells", "Select all cells", Notebook, NB_COMMAND).keys(&["cmd-a"]),
        a("notebook::InsertAbove", "notebook::InsertAbove", "Insert cell above", Notebook, NB_COMMAND).regular(&["a"]).vim(&["a"]),
        a("notebook::InsertBelow", "notebook::InsertBelow", "Insert cell below", Notebook, NB_COMMAND).regular(&["b"]).vim(&["b"]),
        a("notebook::DeleteCells", "notebook::DeleteCells", "Delete cells", Notebook, NB_COMMAND)
            .keys(&["cmd-backspace"])
            .regular(&["d d"])
            .vim(&["d d"]),
        a("notebook::UndoCells", "notebook::UndoCells", "Undo cell change", Notebook, NB_COMMAND).regular(&["z"]).vim(&["z", "u"]),
        a("notebook::RedoCells", "notebook::RedoCells", "Redo cell change", Notebook, NB_COMMAND)
            .regular(&["shift-z"])
            .vim(&["shift-z", "ctrl-r"]),
        a("notebook::CutCells", "notebook::CutCells", "Cut cells", Notebook, NB_COMMAND).keys(&["cmd-x"]).regular(&["x"]).vim(&["x"]),
        a("notebook::CopyCells", "notebook::CopyCells", "Copy cells", Notebook, NB_COMMAND).keys(&["cmd-c"]).regular(&["c"]).vim(&["c"]),
        a("notebook::PasteBelow", "notebook::PasteBelow", "Paste cells below", Notebook, NB_COMMAND)
            .keys(&["cmd-v"])
            .regular(&["v"])
            .vim(&["v"]),
        a("notebook::PasteAbove", "notebook::PasteAbove", "Paste cells above", Notebook, NB_COMMAND)
            .keys(&["cmd-shift-v"])
            .regular(&["shift-v"])
            .vim(&["shift-v"]),
        // VS Code's ⌥↑ ⌥↓ and JupyterLab 4's ⌃⇧↑ ⌃⇧↓; in Vim mode also
        // `[e` `]e`, as Code's Move lines (⇧J ⇧K are Jupyter's extend).
        a("notebook::MoveCellsUp", "notebook::MoveCellsUp", "Move cells up", Notebook, NB_COMMAND)
            .keys(&["alt-up", "ctrl-shift-up"])
            .vim(&["[ e"]),
        a("notebook::MoveCellsDown", "notebook::MoveCellsDown", "Move cells down", Notebook, NB_COMMAND)
            .keys(&["alt-down", "ctrl-shift-down"])
            .vim(&["] e"]),
        a("notebook::MakeCode", "notebook::MakeCode", "Make code", Notebook, NB_COMMAND).regular(&["y"]).vim(&["y"]),
        a("notebook::MakeMarkdown", "notebook::MakeMarkdown", "Make Markdown", Notebook, NB_COMMAND).regular(&["m"]).vim(&["m"]),
        a("notebook::MakeRaw", "notebook::MakeRaw", "Make raw", Notebook, NB_COMMAND).regular(&["r"]).vim(&["r"]),
        a("notebook::MergeCells", "notebook::MergeCells", "Merge cells", Notebook, NB_COMMAND).regular(&["shift-m"]).vim(&["shift-m"]),
        a("notebook::MergeAbove", "notebook::MergeAbove", "Merge with the cell above", Notebook, NB_COMMAND).keys(&["ctrl-backspace"]),
        a("notebook::MergeBelow", "notebook::MergeBelow", "Merge with the cell below", Notebook, NB_COMMAND).keys(&["ctrl-shift-m"]),
        // In the cell: both spellings, as ⇧− can arrive as `_`. Bound
        // after Code's ⌃⇧− (Go forward), so this wins in a cell.
        a("notebook::SplitCell", "notebook::SplitCell", "Split the cell at the cursor", Notebook, NOTEBOOK_CELL)
            .keys(&["ctrl-shift--", "ctrl-_"])
            .vim_in("Notebook", &["space e s"]),
        a("notebook::RunAll", "notebook::RunAll", "Run all cells", Notebook, NOTEBOOK).vim(&["space e a"]),
        a("notebook::RunAbove", "notebook::RunAbove", "Run the cells above", Notebook, NOTEBOOK).vim(&["space e k"]),
        a("notebook::RunBelow", "notebook::RunBelow", "Run this cell and below", Notebook, NOTEBOOK).vim(&["space e j"]),
        // `i i` is regular mode's: in Vim mode `i` edits the cell, so ⌃C
        // (the chat's Stop) interrupts.
        a("notebook::InterruptKernel", "notebook::InterruptKernel", "Interrupt the kernel", Notebook, NOTEBOOK)
            .keys(&["cmd-."])
            .regular_in(NB_COMMAND_KEYS, &["i i"])
            .vim(&["space e i"])
            .vim_in(NB_COMMAND_KEYS, &["ctrl-c"]),
        a("notebook::RestartKernel", "notebook::RestartKernel", "Restart the kernel", Notebook, NOTEBOOK)
            .regular_in(NB_COMMAND_KEYS, &["0 0"])
            .vim(&["space e shift-r"])
            .vim_in(NB_COMMAND_KEYS, &["0 0"]),
        a("notebook::RestartRunAll", "notebook::RestartRunAll", "Restart and run all", Notebook, NOTEBOOK).vim(&["space e shift-a"]),
        a("notebook::ToggleOutput", "notebook::ToggleOutput", "Hide or show outputs", Notebook, NB_COMMAND).regular(&["o"]).vim(&["o"]),
        a(
            "notebook::ToggleOutputScrolling",
            "notebook::ToggleOutputScrolling",
            "Scroll long outputs or show them in full",
            Notebook,
            NB_COMMAND,
        )
        .regular(&["shift-o"])
        .vim(&["shift-o"]),
        a("notebook::ToggleInput", "notebook::ToggleInput", "Hide or show the input", Notebook, NOTEBOOK).vim(&["space e h"]),
        a("notebook::ClearOutputs", "notebook::ClearOutputs", "Clear the cells’ outputs", Notebook, NB_COMMAND)
            .keys(&["alt-delete"])
            .vim(&["space e c"]),
        a("notebook::ClearAllOutputs", "notebook::ClearAllOutputs", "Clear all outputs", Notebook, NOTEBOOK).vim(&["space e shift-c"]),
        a("notebook::ToggleAllOutputs", "notebook::ToggleAllOutputs", "Hide or show all outputs", Notebook, NOTEBOOK).vim(&["space e o"]),
        a("notebook::ChooseKernel", "notebook::ChooseKernel", "Choose the kernel", Notebook, NOTEBOOK).vim(&["space e n"]),
        // Terminal: Tab and Shift-Tab are the shell's (completion). Clear moves
        // to ⌥⌘K so ⌘K opens the palette here too (Q6); the shell's ⌃L clears.
        a("terminal::Copy", "terminal_pane::CopySelection", "Copy", Terminal, TERMINAL).keys(&["cmd-c"]).quiet(),
        a("terminal::Paste", "terminal_pane::PasteText", "Paste", Terminal, TERMINAL).keys(&["cmd-v"]).quiet(),
        a("terminal::Clear", "terminal_pane::Clear", "Clear terminal", Terminal, TERMINAL).keys(&["cmd-alt-k"]),
        a("terminal::SendTab", "terminal_pane::SendTab", "Tab to the shell", Terminal, TERMINAL).keys(&["tab"]).quiet(),
        a("terminal::SendBacktab", "terminal_pane::SendBacktab", "Shift-Tab to the shell", Terminal, TERMINAL).keys(&["shift-tab"]).quiet(),
        // Chat: T3 Code's keys, but ⇧⌘[ ⇧⌘] are tabs everywhere and chats
        // move to ⌥⌘[ ⌥⌘] (Q7).
        a("chat::Copy", "chat_pane::CopySelection", "Copy", Chat, CHAT).keys(&["cmd-c"]).quiet(),
        a("chat::Find", "chat_find::FindInChat", "Find in chat", Chat, CHAT)
            .keys(&["cmd-f"])
            .also(Some("ChatFindBar"), &["cmd-f"])
            .vim(&["/"]),
        a("chat::FindNext", "chat_find::FindNextInChat", "Find next in chat", Chat, CHAT)
            .keys(&["cmd-g"])
            .also(Some("ChatFindBar"), &["cmd-g"])
            .vim(&["n"]),
        a("chat::FindPrevious", "chat_find::FindPreviousInChat", "Find previous in chat", Chat, CHAT)
            .keys(&["cmd-shift-g"])
            .also(Some("ChatFindBar"), &["cmd-shift-g"])
            .vim(&["shift-n"]),
        a("chat::NewChat", "chat_keys::NewChatKey", "New chat", Chat, CHAT).keys(&["cmd-n"]).vim(&["space a n"]),
        a("chat::PreviousChat", "chat_keys::PreviousChat", "Previous chat", Chat, CHAT).keys(&["cmd-alt-["]).vim(&["space a ["]),
        a("chat::NextChat", "chat_keys::NextChat", "Next chat", Chat, CHAT).keys(&["cmd-alt-]"]).vim(&["space a ]"]),
        a("chat::ToggleModelPicker", "chat_keys::ToggleModelPicker", "Choose the model", Chat, CHAT)
            .keys(&["alt-cmd-/"])
            .vim(&["space a m"]),
        a("chat::OpenEffortMenu", "chat_keys::OpenEffortMenu", "Choose the effort", Chat, CHAT).keys(&["cmd-shift-e"]).vim(&["space a e"]),
        a("chat::OpenPermissionsMenu", "chat_keys::OpenPermissionsMenu", "Choose the permissions", Chat, CHAT)
            .keys(&["cmd-shift-a"])
            .vim(&["space a p"]),
        a("chat::Show1", "chat_keys::JumpToChat1", "Show chat 1", Chat, CHAT).keys(&["alt-cmd-1"]).vim(&["space a 1"]),
        a("chat::Show2", "chat_keys::JumpToChat2", "Show chat 2", Chat, CHAT).keys(&["alt-cmd-2"]).vim(&["space a 2"]),
        a("chat::Show3", "chat_keys::JumpToChat3", "Show chat 3", Chat, CHAT).keys(&["alt-cmd-3"]).vim(&["space a 3"]),
        a("chat::Show4", "chat_keys::JumpToChat4", "Show chat 4", Chat, CHAT).keys(&["alt-cmd-4"]).vim(&["space a 4"]),
        a("chat::Show5", "chat_keys::JumpToChat5", "Show chat 5", Chat, CHAT).keys(&["alt-cmd-5"]).vim(&["space a 5"]),
        a("chat::Show6", "chat_keys::JumpToChat6", "Show chat 6", Chat, CHAT).keys(&["alt-cmd-6"]).vim(&["space a 6"]),
        a("chat::Show7", "chat_keys::JumpToChat7", "Show chat 7", Chat, CHAT).keys(&["alt-cmd-7"]).vim(&["space a 7"]),
        a("chat::Show8", "chat_keys::JumpToChat8", "Show chat 8", Chat, CHAT).keys(&["alt-cmd-8"]).vim(&["space a 8"]),
        a("chat::Show9", "chat_keys::JumpToChat9", "Show chat 9", Chat, CHAT).keys(&["alt-cmd-9"]).vim(&["space a 9"]),
        a("chat::PasteIntoComposer", "chat_keys::PasteIntoComposer", "Paste into the composer", Chat, CHAT).keys(&["cmd-v"]).quiet(),
        // T3 Code `67eebaca2` (`keybindings.ts`), decided November 4, 2026:
        // ⇧⌘V pastes long text inline instead of as a file; ⇧⌘C Copy link and
        // ⇧⌘S Settle as T3; Pin on ⌥⌘P (⇧⌘P opens Commands) and the list on
        // ⌥⌘B (⌘B is bold), beside the chats' other ⌥⌘ keys; F2 renames.
        a("chat::PasteAsText", "chat_keys::PasteAsText", "Paste into the composer as text, however long", Chat, CHAT)
            .keys(&["cmd-shift-v"]),
        // ⌘S stashes the prompt (T3's `composer.stash`); notes' ⌘S is NotePane's only.
        a("chat::StashPrompt", "chat_keys::StashPrompt", "Stash the prompt, or bring a stashed one back", Chat, CHAT)
            .keys(&["cmd-s"])
            .vim(&["space a k"]),
        // ⌘Z off the text fields undoes the list's last action (T3's `thread.undo`).
        a(
            "chat::Undo",
            "chat_keys::UndoListAction",
            "Undo the chat list’s last action",
            Chat,
            Some("ChatPane && !NotolibraEditor && !Input"),
        )
        .keys(&["cmd-z"]),
        // Inside the open model picker, ⌘1–9 choose the listed model (T3's
        // `modelPicker.jump`); everywhere else they stay the workspaces' (Nov 4).
        a("chat::PickModel1", "chat_model_picker::PickModel1", "Choose model 1 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-1"]),
        a("chat::PickModel2", "chat_model_picker::PickModel2", "Choose model 2 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-2"]),
        a("chat::PickModel3", "chat_model_picker::PickModel3", "Choose model 3 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-3"]),
        a("chat::PickModel4", "chat_model_picker::PickModel4", "Choose model 4 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-4"]),
        a("chat::PickModel5", "chat_model_picker::PickModel5", "Choose model 5 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-5"]),
        a("chat::PickModel6", "chat_model_picker::PickModel6", "Choose model 6 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-6"]),
        a("chat::PickModel7", "chat_model_picker::PickModel7", "Choose model 7 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-7"]),
        a("chat::PickModel8", "chat_model_picker::PickModel8", "Choose model 8 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-8"]),
        a("chat::PickModel9", "chat_model_picker::PickModel9", "Choose model 9 in the picker", Chat, Some("ChatModelPicker"))
            .keys(&["cmd-9"]),
        a("chat::CopyChatLink", "chat_keys::CopyChatLink", "Copy the chat’s link", Chat, CHAT).keys(&["cmd-shift-c"]).vim(&["space a y"]),
        a("chat::SettleChat", "chat_keys::SettleChat", "Settle or un-settle the chat", Chat, CHAT)
            .keys(&["cmd-shift-s"])
            .vim(&["space a shift-s"]),
        a("chat::PinChat", "chat_keys::PinChat", "Pin or unpin the chat", Chat, CHAT).keys(&["alt-cmd-p"]).vim(&["space a shift-p"]),
        a("chat::RenameChat", "chat_keys::RenameChat", "Rename the chat", Chat, CHAT).keys(&["f2"]).vim(&["space a r"]),
        a("chat::MarkChatUnread", "chat_keys::MarkChatUnread", "Mark the chat unread", Chat, CHAT).vim(&["space a u"]),
        a("chat::ToggleChatList", "chat_keys::ToggleChatList", "Show or hide the chats", Chat, CHAT)
            .keys(&["alt-cmd-b"])
            .vim(&["space a l"]),
        a("chat::FocusChatList", "chat_keys::FocusChatList", "Search the chats", Chat, CHAT).vim(&["space a /"]),
        // §5.6: ⌘. (HIG), and ⌃C in the timeline or the composer's normal
        // mode (the composer passes it on there, `editor::view::vim`).
        a("chat::Stop", "chat_pane::StopReply", "Stop the reply", Chat, CHAT).keys(&["cmd-."]).vim(&["ctrl-c"]),
        // T3's ⌥↑ at the composer's start stays the composer's own key.
        // From the palette only (features audit P2 33).
        a("chat::RestartSession", "chat_pane::RestartSession", "Restart the agent's session", Chat, CHAT),
        // The Usage page, from anywhere (T3's ⌘U is Undo selection here; ⌥⌘U is free).
        a("chat::ShowUsage", "chat_pane::ShowUsage", "Show usage", Chat, WORKSPACE).keys(&["alt-cmd-u"]).vim(&["space a shift-u"]),
        a("chat::EditQueued", "chat_pane::EditLastQueued", "Edit the last queued message", Chat, CHAT).vim(&["space e q"]),
        // The timeline in Vim mode (`chat::pane::timeline_keys`), §5.6.
        a("chat::ScrollDown", "chat_pane::ScrollChatDown", "Scroll down", Chat, Some(CHAT_TIMELINE)).vim(&["j", "ctrl-e"]).quiet(),
        a("chat::ScrollUp", "chat_pane::ScrollChatUp", "Scroll up", Chat, Some(CHAT_TIMELINE)).vim(&["k", "ctrl-y"]).quiet(),
        a("chat::HalfPageDown", "chat_pane::HalfPageChatDown", "Half a page down", Chat, Some(CHAT_TIMELINE)).vim(&["d", "ctrl-d"]).quiet(),
        a("chat::HalfPageUp", "chat_pane::HalfPageChatUp", "Half a page up", Chat, Some(CHAT_TIMELINE)).vim(&["u", "ctrl-u"]).quiet(),
        a("chat::NextMessage", "chat_pane::NextMessage", "Next message", Chat, Some(CHAT_TIMELINE)).vim(&["] m"]).quiet(),
        a("chat::PreviousMessage", "chat_pane::PreviousMessage", "Previous message", Chat, Some(CHAT_TIMELINE)).vim(&["[ m"]).quiet(),
        a("chat::FirstMessage", "chat_pane::FirstMessage", "First message", Chat, Some(CHAT_TIMELINE)).vim(&["g g"]).quiet(),
        a("chat::LastMessage", "chat_pane::LastMessage", "Last message", Chat, Some(CHAT_TIMELINE)).vim(&["shift-g"]).quiet(),
        a("chat::CopyMessage", "chat_pane::CopyMessage", "Copy the message", Chat, Some(CHAT_TIMELINE)).vim(&["y y"]),
        // The chat list's rows in Vim mode (`chat::pane::chat_list`); deeper
        // than the timeline's, so they win there. Enter opens, as without Vim.
        a("chat::ListDown", "chat_list::ChatListDown", "Next chat in the list", Chat, Some(CHAT_LIST_ROWS)).vim(&["j"]).quiet(),
        a("chat::ListUp", "chat_list::ChatListUp", "Previous chat in the list", Chat, Some(CHAT_LIST_ROWS)).vim(&["k"]).quiet(),
        a("chat::ListFirst", "chat_list::ChatListFirst", "First chat in the list", Chat, Some(CHAT_LIST_ROWS)).vim(&["g g"]).quiet(),
        a("chat::ListLast", "chat_list::ChatListLast", "Last chat in the list", Chat, Some(CHAT_LIST_ROWS)).vim(&["shift-g"]).quiet(),
        a("chat::ListSearch", "chat_list::ChatListSearch", "Search the list", Chat, Some(CHAT_LIST_ROWS)).vim(&["/"]).quiet(),
        // ⌘L from notes, PDFs, books, code and terminals (Cursor's key),
        // handled by the workspace; ⇧⌘L in a page, where ⌘L is the
        // address bar (Q5).
        a("chat::AddToChat", "chat::AddToChat", "Add to chat", Chat, WORKSPACE)
            .keys(&["cmd-l"])
            .also(BROWSER, &["cmd-shift-l"])
            .vim(&["space a a"]),
        // Tutor mode: Add to chat goes to the lesson's tutor (docs/learn.md → Tutor mode).
        a("chat::ToggleTutorMode", "chat::ToggleTutorMode", "Toggle tutor mode", Chat, WORKSPACE).keys(&["alt-cmd-l"]).vim(&["space a t"]),
        // Learn: bound after the note editor's Escape, so Learn's wins in its
        // embedded editors (focus returns to the page, whose keys then work).
        a("learn::CopyExplainerSelection", "learn_explainer::CopyExplainerSelection", "Copy", Learn, Some("LearnExplainer"))
            .keys(&["cmd-c"])
            .quiet(),
        a("learn::FindInExplainer", "learn_explainer_find::FindInExplainer", "Find in explainer", Learn, Some("LearnExplainer"))
            .keys(&["cmd-f"])
            .vim(&["/"]),
        a("learn::Copy", "learn::CopyLearnSelection", "Copy", Learn, Some("LearnPane")).keys(&["cmd-c"]).quiet(),
        // Back and forward through the chats a pane showed and Learn's pages
        // (§5.3): ⌘[ ⌘] off the text, Vim's `H` `L` and ⌃O ⌃I. Learn reads
        // its own unshifted letters only, so `H` `L` are free there too.
        a("chat::Back", "chat_pane::ChatBack", "Previous chat viewed", Chat, Some(CHAT_TIMELINE))
            .keys(&["cmd-["])
            .vim(&["shift-h", "ctrl-o"]),
        a("chat::Forward", "chat_pane::ChatForward", "Next chat viewed", Chat, Some(CHAT_TIMELINE))
            .keys(&["cmd-]"])
            .vim(&["shift-l", "ctrl-i"]),
        a("learn::Back", "learn_pane::LearnBack", "Back", Learn, Some("LearnPane && !NotolibraEditor && !ChatPane"))
            .keys(&["cmd-["])
            .vim(&["shift-h", "ctrl-o"]),
        a("learn::Forward", "learn_pane::LearnForward", "Forward", Learn, Some("LearnPane && !NotolibraEditor && !ChatPane"))
            .keys(&["cmd-]"])
            .vim(&["shift-l", "ctrl-i"]),
        // Learn by keyboard (docs/keymaps.md → Learn; `learn/vim_keys.rs`):
        // hints over every control, the page's scroll and its parts. They
        // keep clear of Learn's own letters, and stand aside while hints show.
        a("learn::Hints", "learn_vim::Hints", "Click a control by its hint", Learn, LEARN_PAGE).vim(&["f"]),
        a("learn::FocusText", "learn_vim::FocusText", "Focus the first text box", Learn, LEARN_PAGE).vim(&["g i"]),
        a("learn::ScrollDown", "learn_vim::ScrollDown", "Scroll down", Learn, LEARN_PAGE).vim(&["j", "ctrl-e"]).quiet(),
        a("learn::ScrollUp", "learn_vim::ScrollUp", "Scroll up", Learn, LEARN_PAGE).vim(&["k", "ctrl-y"]).quiet(),
        a("learn::HalfPageDown", "learn_vim::HalfPageDown", "Half a page down", Learn, LEARN_PAGE).vim(&["ctrl-d"]).quiet(),
        a("learn::HalfPageUp", "learn_vim::HalfPageUp", "Half a page up", Learn, LEARN_PAGE).vim(&["ctrl-u"]).quiet(),
        a("learn::ScrollToTop", "learn_vim::ScrollToTop", "Scroll to the top (the map: fit)", Learn, LEARN_PAGE).vim(&["g g"]).quiet(),
        a("learn::ScrollToBottom", "learn_vim::ScrollToBottom", "Scroll to the bottom", Learn, LEARN_PAGE).vim(&["shift-g"]).quiet(),
        a("learn::NextPart", "learn_vim::NextPart", "Next question, item or part", Learn, LEARN_PAGE).vim(&["n", "] ]"]),
        a("learn::PreviousPart", "learn_vim::PreviousPart", "Previous question, item or part", Learn, LEARN_PAGE).vim(&["shift-n", "[ ["]),
        a("learn::TypeAnswer", "learn_vim::TypeAnswer", "Type the answer (the first text box)", Learn, LEARN_PAGE).vim(&["i"]),
        a("learn::PanLeft", "learn_vim::PanLeft", "Pan the map left", Learn, LEARN_MAP).vim(&["h"]).quiet(),
        a("learn::PanRight", "learn_vim::PanRight", "Pan the map right", Learn, LEARN_MAP).vim(&["l"]).quiet(),
        a("learn::ZoomIn", "learn_vim::ZoomIn", "Zoom the map in", Learn, LEARN_MAP).vim(&["+", "=", "z i"]),
        a("learn::ZoomOut", "learn_vim::ZoomOut", "Zoom the map out", Learn, LEARN_MAP).vim(&["-", "z o"]),
        a("learn::FitMap", "learn_vim::FitMap", "Fit the map to the pane", Learn, LEARN_MAP).vim(&["0", "z 0"]),
        // §5.10: the Artboard's palette is the app palette's Artboard scope
        // (its ⇧⌘P, released above, opens it too), and `:` in a board.
        a("palette::BoardCommands", "tools::OpenBoardCommands", "Artboard commands", Artboard, Some("Artboard")).vim(&[":"]),
        // §5.10: `h` `j` `k` `l` in the Library's grid; its arrows stay its own.
        a("library::GridLeft", "library_grid::GridLeft", "Move left", Library, Some("Library")).vim(&["h"]).quiet(),
        a("library::GridRight", "library_grid::GridRight", "Move right", Library, Some("Library")).vim(&["l"]).quiet(),
        a("library::GridUp", "library_grid::GridUp", "Move up", Library, Some("Library")).vim(&["k"]).quiet(),
        a("library::GridDown", "library_grid::GridDown", "Move down", Library, Some("Library")).vim(&["j"]).quiet(),
        a("learn::LeaveBox", "learn::LeaveLearnBox", "Leave the answer box", Learn, Some("LearnPane > NotolibraEditor"))
            .keys(&["escape"])
            .quiet(),
        // Learn's text boxes in turn (a question's answer, then its
        // thinking), as a form's Tab: from the page, and from a box in Vim's
        // normal mode (in insert and in regular mode Tab indents a list).
        // After the note editor's Tab, so these win in the box.
        a("learn::NextField", "learn_vim::NextField", "Next text box", Learn, LEARN_PAGE)
            .keys(&["tab"])
            .vim_in(LEARN_BOX_NORMAL, &["tab"])
            .quiet(),
        a("learn::PreviousField", "learn_vim::PreviousField", "Previous text box", Learn, LEARN_PAGE)
            .keys(&["shift-tab"])
            .vim_in(LEARN_BOX_NORMAL, &["shift-tab"])
            .quiet(),
        // The forward button (Next, Finish) from anywhere in Learn, its
        // answer boxes too: after the note editor's ⌘↵, so this wins there.
        a("learn::Next", "learn_vim::Next", "Next question (or Finish)", Learn, LEARN_PAGE)
            .keys(&["cmd-enter"])
            .also(Some("LearnPane > NotolibraEditor"), &["cmd-enter"]),
    ]
}
