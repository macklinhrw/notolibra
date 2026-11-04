//! Opening the block chooser from the editor and inserting its choice:
//! `pick` in src/editor/block-commands.ts, with `BlockRuntime.reference`
//! (src/blocks/runtime.ts) for the source's id.
//!
//! The triggers (`((`, the `/` menu's block commands, Cmd-Shift-B and
//! Cmd-Alt-Shift-B) preserve the range to replace and its text. On a choice
//! the source block gets a `^sb-…` id if it has none: in this note through
//! the editor, as `copy_blocks` does; in another note by rewriting its file
//! if it is unchanged since read. The markup then replaces the range if it
//! still holds the original text. Failures go to the pane's status line
//! (`EditorEvent::Error`).

use super::view::{EditorEvent, NoteEditor, ViewMode};
use crate::block_index::{self, Hit, Page};
use crate::block_picker::{BlockPicker, PickerEvent};
use gpui_kit::gpui::{AnyElement, AppContext as _, Context, Entity, Focusable as _, IntoElement as _, Subscription, Window};
use note_model::blocks::{ReferenceKind, block_markup, blocks_in};
use std::sync::Arc;

/// The chooser's state in the editor (`pending`, `chooser`).
#[derive(Default)]
pub struct ChooserState {
    /// Asked for by a trigger; opened on the next frame, which has a window.
    request: Option<(ReferenceKind, String)>,
    picker: Option<(Entity<BlockPicker>, Subscription)>,
    pending: Option<Pending>,
}

/// The preserved insertion range and what it held.
struct Pending {
    kind: ReferenceKind,
    from: usize,
    to: usize,
    original: String,
    note: String,
}

impl NoteEditor {
    /// `pick(kind, range, query)`: keeps `from..to` and its text, and opens
    /// the chooser. Nothing opens while one is open or in Reading view.
    pub(super) fn request_block_chooser(&mut self, kind: ReferenceKind, from: usize, to: usize, query: String) {
        let state = &self.block_chooser;
        if state.pending.is_some() || self.note_path().is_empty() || self.vault_root().is_none() || self.mode() == ViewMode::Reading {
            return;
        }
        let Some(original) = self.text().get(from..to).map(str::to_owned) else { return };
        let note = self.note_path().to_owned();
        self.block_chooser.pending = Some(Pending { kind, from, to, original, note });
        self.block_chooser.request = Some((kind, query));
    }

    /// Mod-Shift-B and Mod-Alt-Shift-B: the chooser for the main selection,
    /// which the markup replaces.
    pub(super) fn choose_block_for_selection(&mut self, kind: ReferenceKind, cx: &mut Context<Self>) {
        let sel = self.model.main_selection();
        self.request_block_chooser(kind, sel.from() as usize, sel.to() as usize, String::new());
        cx.notify();
    }

    /// Whether the chooser is open, for verification runs.
    pub fn block_chooser(&self) -> Option<Entity<BlockPicker>> {
        self.block_chooser.picker.as_ref().map(|(picker, _)| picker.clone())
    }

    /// Where the open note's body starts in the editor's text: after valid
    /// frontmatter in Markdown source, which shows the whole file.
    fn body_offset(&self) -> usize {
        if self.mode() == ViewMode::Source {
            note_model::frontmatter::inspect_frontmatter(self.text()).body_start().unwrap_or(0)
        } else {
            0
        }
    }

    /// The open note's page, from the editor's text.
    fn live_page(&self) -> Arc<Page> {
        let offset = self.body_offset();
        let path = self.note_path();
        Arc::new(if offset == 0 {
            Page::from_body(path, self.text(), self.model.tree())
        } else {
            let body = &self.text()[offset..];
            Page::from_body(path, body, &markdown::parse(body))
        })
    }

    /// The overlay, opening a requested chooser first. Called from `render`.
    pub(super) fn block_chooser_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some((kind, query)) = self.block_chooser.request.take()
            && let (Some(root), Some(pending)) = (self.vault_root().map(|p| p.to_path_buf()), self.block_chooser.pending.as_ref())
        {
            let position = pending.from.checked_sub(self.body_offset());
            let live = self.live_page();
            let picker = cx.new(|cx| BlockPicker::new(kind, root, live, position, &query, window, cx));
            let subscription = cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
                let PickerEvent::Finish(hit) = event;
                let hit = hit.clone();
                this.block_chooser.picker = None;
                // Its blur goes with it.
                ::ui::forget_modal_frame(crate::block_picker::FRAME, window, cx);
                // `finally { view.focus() }`.
                window.focus(&this.focus_handle(cx), cx);
                match hit {
                    Some(hit) => this.insert_block_reference(hit, cx),
                    None => this.block_chooser.pending = None,
                }
                cx.notify();
            });
            let focus = picker.clone();
            cx.defer_in(window, move |_, window, cx| focus.update(cx, |picker, cx| picker.focus_input(window, cx)));
            self.block_chooser.picker = Some((picker, subscription));
        }
        self.block_chooser.picker.as_ref().map(|(picker, _)| picker.clone().into_any_element())
    }

    /// `reference(hit, kind)`, then the insertion at the preserved range.
    fn insert_block_reference(&mut self, hit: Hit, cx: &mut Context<Self>) {
        let Some(mut pending) = self.block_chooser.pending.take() else { return };
        if pending.note != self.note_path() {
            return;
        }
        let Some(root) = self.vault_root().map(|p| p.to_path_buf()) else { return };
        let snapshot = block_index::latest(&root).unwrap_or_default();
        let live = self.live_page();
        let id_count = |id: &str| snapshot.id_count(Some(&live), id);
        let markup = if hit.path() == pending.note {
            // This note: the marker goes in through the editor, and the
            // preserved range moves with it.
            let offset = self.body_offset();
            let text = self.text().to_owned();
            let body = &text[offset..];
            let parsed;
            let tree = if offset == 0 {
                self.model.tree()
            } else {
                parsed = markdown::parse(body);
                &parsed
            };
            let blocks = blocks_in(body, tree);
            match block_index::identify(&blocks, body, hit.block(), id_count, super::view::new_block_id) {
                Ok(identified) => {
                    if let Some((at, marker)) = &identified.edit
                        && self.model.replace((offset + at) as u32..(offset + at) as u32, marker)
                    {
                        if let Some(changes) = self.model.last_changes() {
                            pending.from = note_model::changes::map_pos(pending.from, changes, -1);
                            pending.to = note_model::changes::map_pos(pending.to, changes, 1);
                        }
                        self.changed(cx);
                    }
                    Ok(block_markup(hit.path(), &identified.id, pending.kind, &identified.text))
                }
                Err(message) => Err(message.to_owned()),
            }
        } else {
            block_index::reference_on_disk(&root, &hit, pending.kind, id_count, super::view::new_block_id)
        };
        let result = markup.and_then(|insert| {
            if self.mode() == ViewMode::Reading || self.text().get(pending.from..pending.to) != Some(pending.original.as_str()) {
                return Err("The destination changed. Choose the block again.".to_owned());
            }
            self.model.replace(pending.from as u32..pending.to as u32, &insert);
            self.model.set_selection(super::model::Sel::caret((pending.from + insert.len()) as u32));
            self.changed(cx);
            Ok(())
        });
        if let Err(message) = result {
            log::info!("block chooser: {message}");
            cx.emit(EditorEvent::Error(message));
        }
    }
}
