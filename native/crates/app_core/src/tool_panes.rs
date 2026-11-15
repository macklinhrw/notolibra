//! What the navigation tool panes (Search, Outline, Calendar…, the app's
//! `tools`) and panes like them (the Vault graph) share: the events they send
//! their host, and small helpers.

use crate::host::LinkOptions;
use gpui_kit::*;
use serde_json::{Map, Value};

/// What a tool pane asks of its host.
#[derive(Clone, Debug)]
pub enum ToolEvent {
    /// Saves keys of the pane's state (`panes.patch(id, state)`).
    State(Map<String, Value>),
    /// `openNote(path, options, origin)`: a vault-relative path.
    OpenNote { path: String, options: LinkOptions },
    /// `openMention`: a note at a byte offset of its file.
    OpenAt { path: String, offset: usize, options: LinkOptions },
    /// `openLink(from, target)`: a tag page, created if missing, then opened.
    OpenLink { from: String, target: String, options: LinkOptions },
    /// `jumpToPosition(pane, position, focus)`: an editor position (the
    /// note's text after its header) in a note pane.
    Jump { pane: String, position: usize, focus: bool },
    /// Opens or creates the daily note for a day (`openDailyNote`).
    OpenDaily { day: String, options: LinkOptions, path: Option<String> },
    /// `createConfigured({ kind, day })`: a periodic note.
    Periodic { kind: note_model::creation::PeriodKind, day: String },
    /// `workspace.create(title)`: a page in the inbox, opened kept.
    CreatePage(String),
    /// Activates an open tab (`activateTab`): pane `pane` of workspace
    /// `workspace` (pane ids can repeat across workspaces), switching to
    /// that workspace first when it isn't shown.
    ActivateTab { workspace: String, pane: String },
    /// Opens a web address in a new tab (the palette's Web results).
    OpenUrl(String),
    /// Launches an applet by its id (`launcher::applets`).
    Launch(&'static str),
    /// The palette closed.
    Close,
}

/// One key of pane state.
pub fn patch(key: &str, value: Value) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(key.to_owned(), value);
    map
}

/// A focus ring: `outline: 2px solid var(--accent)` offset by `offset` px
/// (negative insets it), around a box with `radius`.
pub fn ring(color: Hsla, offset: f32, radius: f32) -> Div {
    div()
        .absolute()
        .top(px(-offset - 2.))
        .left(px(-offset - 2.))
        .right(px(-offset - 2.))
        .bottom(px(-offset - 2.))
        .border_2()
        .border_color(color)
        .rounded(px(radius + offset + 2.))
}

/// `toLocaleString()` for counts: thousands separated by commas.
pub fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Unsaved note texts by path, for searches that must see drafts.
pub type Drafts = std::rc::Rc<dyn Fn(&App) -> Vec<(String, String)>>;
