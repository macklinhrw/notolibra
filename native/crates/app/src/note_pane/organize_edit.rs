//! The note pane's side of the Organize applets (`crate::organize::notes`):
//! its draft as the Tasks applet reads it, and an edit applied to it as an
//! external change (outside the editor's undo history, caret kept), then
//! saved as typing is. A child module of `note_pane`, as
//! `workspace/note_bridge.rs` is, so it reaches the pane's draft state.

use super::NotePane;
use gpui_kit::*;

impl NotePane {
    /// The open note's whole text as edited (LF). Edits build on it
    /// whatever happened on disk: disk changes merge into it.
    pub fn organize_draft(&self, cx: &App) -> String {
        self.text(cx)
    }

    /// Replaces the note's text with `text` (an edit made by an applet), as
    /// one more change to its draft (and its shared text CRDT), and saves it
    /// as typing would.
    pub fn apply_organize_edit(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.replace("\r\n", "\n");
        if self.text(cx) == text {
            return;
        }
        self.layout(&text, false, cx);
        self.push_text(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Whether the pane has unsaved edits.
    pub fn organize_dirty(&self, cx: &App) -> bool {
        self.dirty(cx)
    }
}
