//! What an Organize pane asks of the workspace, and the notices the Tasks
//! applet shows (`NoticeBar`, `completeWithNotice`).

use crate::host::LinkOptions;
use organize::actions::CompletionUndo;
use organize::document::TaskRef;
use serde_json::{Map, Value};

#[derive(Clone, Debug)]
pub enum PaneEvent {
    /// Saves keys of the pane's state (`panes.patch(id, state)`).
    State(Map<String, Value>),
    /// Shows a note, at a byte offset (`revealTask`): in a nearby pane of
    /// notes, else beside.
    Open { path: String, offset: Option<usize>, options: LinkOptions },
    /// Follows a link written in a task, from its note (`followTaskLink`).
    Link { from: String, target: String, options: LinkOptions },
    /// Opens Settings at a category.
    Settings(&'static str),
    /// Opens an applet with state (`openTool`).
    Applet { kind: &'static str, state: Map<String, Value> },
    /// Ask chat: a Tasks chip for days `from`–`to` (and a project, by
    /// name) in the current chat (`tasksMention`).
    AskChat { title: String, from: String, to: String, project: Option<String> },
}

/// What a notice's Undo does.
#[derive(Clone, Debug)]
pub enum Undo {
    Completion(CompletionUndo),
    /// Restores a skipped occurrence.
    Skip {
        task: TaskRef,
        day: String,
    },
}

/// A short-lived message; completions offer Undo, as in Todoist.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    pub undo: Option<Undo>,
}

impl Notice {
    pub fn text(text: impl Into<String>) -> Notice {
        Notice { text: text.into(), undo: None }
    }
}

pub fn patch(key: &str, value: Value) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(key.to_owned(), value);
    map
}
