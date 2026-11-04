//! Insert template (⌥⇧⌘T, `/template`) into a note: App.tsx's `insertTemplate`. The
//! rendered template's body goes in at the editor's selection with the caret
//! at its first cursor (or its end); its properties merge into the note's
//! (`note_model::creation::insertion`: missing keys added, list values
//! gained, scalar values kept). In Write (live preview) the body is one
//! editor change and the merged header goes through the pane's property
//! path; in source mode both are one editor change. Reading view refuses.
//!
//! A child module of `note_pane` (as `workspace/note_bridge.rs` is), so it
//! reaches the pane's frontmatter and editor.

use super::NotePane;
use crate::editor::ViewMode;
use gpui_kit::*;
use note_model::creation::insertion::template_insertion;
use note_model::creation::templater::RenderedTemplate;
use note_model::frontmatter::{Frontmatter, inspect_frontmatter};

/// LF text, and a byte offset in the original mapped into it.
fn lf(text: &str, offset: usize) -> (String, usize) {
    let offset = offset.min(text.len());
    let before = text[..offset].matches("\r\n").count();
    (text.replace("\r\n", "\n"), offset - before)
}

impl NotePane {
    /// The open note's title, for the template's `{{title}}`.
    pub fn note_title(&self) -> String {
        self.title_text()
    }

    /// Reading view can't take a template.
    pub fn can_insert_template(&self) -> bool {
        self.open.is_some() && self.view != ViewMode::Reading
    }

    /// Inserts a rendered template at the selection. Errors are the
    /// messages the dialog shows.
    pub fn insert_template(&mut self, rendered: &RenderedTemplate, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.open.is_none() {
            return Err("The note is no longer open.".into());
        }
        if self.view == ViewMode::Reading {
            return Err("Switch this note to Write mode to insert a template.".into());
        }
        let original = self.text(cx);
        let insertion = template_insertion(&original, &rendered.content)?;
        let caret = rendered.cursor.map_or(insertion.body.len(), |cursor| cursor.saturating_sub(insertion.template_offset));
        let (body, caret) = lf(&insertion.body, caret);
        let header = insertion.header.map(|header| header.replace("\r\n", "\n"));
        let source = self.view == ViewMode::Source || self.warning.is_some();
        let editor = self.editor.clone();
        if source && let Some(header) = &header {
            let offset = match inspect_frontmatter(&original) {
                Frontmatter::Valid { body_start, .. } => body_start,
                _ => 0,
            };
            editor
                .update(cx, |editor, cx| editor.insert_template(&body, caret, Some((offset, header)), window, cx))
                .ok_or("Place the cursor in the note body to insert a template.")?;
        } else {
            editor.update(cx, |editor, cx| editor.insert_template(&body, caret, None, window, cx));
            if let Some(header) = header {
                self.header_changed(&header, cx);
            }
        }
        self.schedule_save(cx);
        Ok(())
    }
}
