//! `:` in panes (and app commands from an editor's `:`): a command line
//! that runs app commands by Vim's name (`:split`, `:q`, `:tabnew`), by
//! registry id (`:pane::SplitRight`) or by title (`:split right`).

use crate::keymap::Registry;

/// Vim's names for app commands, and the registry ids they run, first
/// available first (`:w` saves whichever pane has focus).
const VIM_NAMES: &[(&[&str], &[&str])] = &[
    (&["sp", "split", "new"], &["pane::SplitDown"]),
    (&["vs", "vsplit", "vne", "vnew"], &["pane::SplitRight"]),
    (&["q", "quit", "clo", "close", "tabc", "tabclose", "bd", "bdelete", "bw", "bwipeout"], &["pane::CloseTab"]),
    (&["qa", "qall", "quita", "quitall", "qa!", "qall!", "wqa", "xa"], &["app::Quit"]),
    (&["on", "only"], &["pane::ToggleMaximize"]),
    (&["tabnew", "tabe", "tabedit", "ene", "enew"], &["pane::NewTab"]),
    (&["tabn", "tabnext", "bn", "bnext"], &["pane::NextTab"]),
    (&["tabp", "tabprevious", "tabN", "tabNext", "bp", "bprevious", "bN", "bNext"], &["pane::PreviousTab"]),
    (&["tabfir", "tabfirst", "tabr", "tabrewind"], &["pane::ShowTab1"]),
    (&["tabl", "tablast"], &["pane::ShowLastTab"]),
    (&["w", "write", "up", "update"], &["notes::Save", "code::Save", "notebook::Save"]),
    (&["e", "edit", "find", "fin"], &["palette::QuickOpen"]),
    (&["h", "help"], &["app::KeysHere"]),
    (&["Ex", "Explore", "Lex", "Lexplore", "Vex", "Vexplore"], &["workspace::OpenFiles"]),
    (&["ter", "terminal"], &["workspace::OpenTerminal"]),
    (&["tabm", "tabmove"], &["pane::MoveTabRight"]),
];

/// Names the editors' own engine runs (`editor_core::vim::ex`), which an
/// editor's `:` keeps.
const ENGINE_NAMES: &[&str] = &[
    "w",
    "write",
    "q",
    "quit",
    "q!",
    "quit!",
    "wq",
    "x",
    "xit",
    "s",
    "substitute",
    "&",
    "d",
    "delete",
    "y",
    "yank",
    "j",
    "join",
    ">",
    "<",
    "noh",
    "nohlsearch",
    "u",
    "undo",
    "red",
    "redo",
    "set",
    "se",
];

/// What `:` says it supports.
pub const SUPPORTED: &str = "Vim's :split :vsplit :q :qa :only :tabnew :tabnext :tabprevious :tabfirst :tablast :w :e :help :Explore :terminal, or any command's id or title from the Commands palette (:pane::SplitRight, :split right); see docs/keymaps.md → Command line";

/// The registry ids `line` runs, in order of preference.
pub fn resolve(line: &str, registry: &Registry) -> Result<Vec<&'static str>, String> {
    let line = line.trim().trim_start_matches(':').trim();
    if line.is_empty() {
        return Ok(Vec::new());
    }
    if let Some((_, ids)) = VIM_NAMES.iter().find(|(names, _)| names.contains(&line)) {
        return Ok(ids.to_vec());
    }
    if let Some(action) = registry.get(line) {
        return Ok(vec![action.id]);
    }
    let wanted = line.to_lowercase();
    if let Some(action) =
        registry.actions.iter().find(|a| a.title.to_lowercase() == wanted || a.title.to_lowercase().replace('’', "'") == wanted)
    {
        return Ok(vec![action.id]);
    }
    Err(format!("E492: Not a command: {line}. Supported: {SUPPORTED}"))
}

/// An editor's `:` line, when it names an app command the editor's engine
/// doesn't run (`:split`, `:tabnew`, `:pane::SplitRight`); `None` leaves it
/// to the engine (`:w`, `:s///`, `:42`, and its errors).
pub fn for_editor(line: &str, registry: &Registry) -> Option<Vec<&'static str>> {
    let word = line.trim().trim_start_matches(':').trim();
    let name = word.split_whitespace().next().unwrap_or("");
    if word.is_empty()
        || ENGINE_NAMES.contains(&name)
        || name.starts_with(|c: char| c.is_ascii_digit() || "%.$',+-/?&<>".contains(c))
        || name.starts_with("s/")
    {
        return None;
    }
    resolve(word, registry).ok().filter(|ids| !ids.is_empty())
}
