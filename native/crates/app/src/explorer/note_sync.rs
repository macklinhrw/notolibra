//! The note pane's side of the Files explorer (`crate::explorer`): opening
//! a file the explorer chose, saving pending edits before a file operation,
//! and following the files an operation (or another app) moved or removed.
//!
//! A child module of `note_pane`, so it reaches the pane's state without
//! widening it; `note_pane.rs` declares it.

use super::NotePane;
use crate::explorer::FilesChange;
use gpui_kit::*;
use std::path::PathBuf;

impl NotePane {
    /// Opens a file chosen in the explorer. The pane edits Markdown only;
    /// other files report that (the Electron app has PDF, EPUB and code
    /// viewers the native prototype doesn't yet).
    pub fn open_from_explorer(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if vault_ops::paths::is_markdown(&path.to_string_lossy()) {
            if self.open.as_ref() != Some(&path) {
                self.open_file(path, window, cx);
            }
            return;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.status = format!("{name}: only Markdown notes open in the native prototype so far").into();
        cx.notify();
    }

    /// Saves pending edits before an explorer operation, as the Electron
    /// app flushes drafts first. An unsaved note stops the operation.
    pub fn flush_for_explorer(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.conflict {
            return Err("The open note changed on disk. Reload it or keep your version before changing files.".into());
        }
        self.save_now(cx);
        if self.dirty(cx) {
            return Err("The open note could not be saved. Resolve the save error before changing files.".into());
        }
        Ok(())
    }

    /// Follows an explorer operation or an external change: the open note
    /// moves with its file (its rewritten links reload) or closes when it
    /// was removed, and the vault's note list refreshes.
    pub fn files_changed(&mut self, change: &FilesChange, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.open.clone() {
            let relative = self.relative(&open).replace('\\', "/");
            let moved = vault_ops::paths::remap_path(&relative, &change.moved);
            let removed = change.removed.iter().any(|gone| vault_ops::paths::within(&relative, gone));
            if moved != relative {
                let to = self.vault.join(&moved);
                self.open = Some(to.clone());
                let (vault, note) = (self.vault.clone(), moved.clone());
                self.editor.update(cx, |editor, _| editor.set_media_source(vault, note));
                // Take a rewrite of the moved note's links (rebased to
                // absolute paths) unless there are unsaved edits, which the
                // usual conflict check then protects.
                if let Ok(raw) = std::fs::read_to_string(&to)
                    && raw != self.disk_text
                    && !self.dirty(cx)
                {
                    self.reload_from_disk(raw, cx);
                }
                self.status = SharedString::default();
                self.mentions.open(Some(moved), window, cx, |pane| &mut pane.mentions);
            } else if removed && !open.exists() {
                // The workspace closes the tabs of files its own operations
                // remove; this view's file went another way (another app,
                // or a hidden workspace's tab). As the Electron app marks
                // such a draft `external`, the tab keeps its note and its
                // text, unsaved, so nothing is lost and nothing is written
                // back unasked: keeping this version saves the file again.
                // (Until October 19, 2026 the view emptied and opened the
                // vault's first note, and its tab followed.)
                self.saved_text.clear();
                self.disk_text.clear();
                self.conflict = true;
                self.status = format!("{relative} was deleted outside this editor. Its text is kept here: keep your version from the ⋯ menu to save it again.").into();
            } else if let Ok(raw) = std::fs::read_to_string(&open)
                && raw != self.disk_text
                && !self.dirty(cx)
            {
                // Its links to moved files were rewritten.
                self.reload_from_disk(raw, cx);
            }
        }
        self.update_catalog(cx);
        cx.notify();
    }
}
