//! The EPUB reader and the Books library in the workspace, as the Electron
//! app's `openNote` opens books (src/workspace/docking.ts): a book opens in
//! the origin's document group, reusing a reader already open for it in
//! any group (`reveal`, so following a highlight from its note navigates
//! the open reader), else filling a new tab's launcher, else the group's
//! clean preview, else a new tab. A link's fragment (a highlight's or
//! bookmark's CFI, or a book href) becomes the pane's `location`.
//!
//! The reader asks to show its notes (`showInNote`): an open view of the
//! note is reused, else the nearest visible note pane shows it, else it
//! opens beside the reader.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::epub::{BooksPane, BooksPaneEvent, EpubPane, EpubPaneEvent};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};

impl PaneWorkspace {
    pub(super) fn mount_epub(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(pane) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let path = pane.resource.clone().unwrap_or_default();
        if !self.vault.join(&path).is_file() {
            return (PaneContent::Missing, Vec::new());
        }
        let vault = self.vault.clone();
        let reader = cx.new(|cx| EpubPane::new(vault, path, pane.state.clone(), window, cx));
        let pane_id = id.to_owned();
        let subscription = cx.subscribe_in(&reader, window, move |this, _, event: &EpubPaneEvent, window, cx| match event {
            EpubPaneEvent::Patch(patch) => this.patch_pane(&pane_id, patch),
            EpubPaneEvent::OpenNote { path, offset } => this.show_book_note(&pane_id, path, *offset, window, cx),
            EpubPaneEvent::OpenUrl(url) => this.open_url(url, Some(&pane_id), window, cx),
            EpubPaneEvent::Title => this.refresh_title(&pane_id, cx),
        });
        (PaneContent::Epub(reader), vec![subscription])
    }

    pub(super) fn mount_books(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let state = self.layout.panels.get(id).map(|pane| pane.state.clone()).unwrap_or_default();
        let vault = self.vault.clone();
        let books = cx.new(|cx| BooksPane::new(vault, &state, window, cx));
        let pane_id = id.to_owned();
        let subscription = cx.subscribe_in(&books, window, move |this, _, event: &BooksPaneEvent, window, cx| match event {
            BooksPaneEvent::Open { path, options } => {
                let absolute = this.vault.join(path);
                this.open_note(&absolute, Some(&pane_id), *options, None, false, window, cx);
            }
            BooksPaneEvent::Patch(patch) => this.patch_pane(&pane_id, patch),
        });
        (PaneContent::Books(books), vec![subscription])
    }

    fn patch_pane(&mut self, id: &str, patch: &Map<String, Value>) {
        if let Some(pane) = self.layout.panels.get_mut(id) {
            for (key, value) in patch {
                pane.state.insert(key.clone(), value.clone());
            }
            self.persist();
        }
    }

    /// `openNote` for a book (`kind === 'epub'`).
    pub(super) fn open_epub(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        fragment: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let keep = options.keep || options.side;
        let location = |fragment: &str| {
            let mut location = Map::new();
            location.insert("fragment".into(), Value::String(fragment.to_owned()));
            location.insert(
                "serial".into(),
                Value::from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)),
            );
            Value::Object(location)
        };
        // `revealTarget`: a reader already open for the book, in any group.
        let existing = (!options.side)
            .then(|| {
                self.ordered_panes()
                    .into_iter()
                    .find(|id| self.layout.panels.get(id).is_some_and(|p| p.kind == "epub" && p.resource.as_deref() == Some(relative)))
            })
            .flatten();
        if let Some(existing) = existing {
            if keep {
                self.keep(&existing, cx);
            }
            if let Some(fragment) = fragment.filter(|f| !f.is_empty()) {
                if let Some(pane) = self.layout.panels.get_mut(&existing) {
                    pane.state.insert("location".into(), location(fragment));
                }
                if let Some(PaneContent::Epub(reader)) = self.contents.get(&existing) {
                    reader.update(cx, |reader, cx| reader.set_location(fragment, cx));
                }
            }
            if !options.background {
                if let Some(group) = self.layout.group_of(&existing).map(|g| g.id.clone()) {
                    self.show_group(&group, cx);
                }
                self.navigating = true;
                self.activate(&existing, false, window, cx);
                self.navigating = false;
                self.visit(&existing);
            }
            self.persist();
            self.sync_history(cx);
            return Some(existing);
        }
        let mut pane = PaneDescriptor::new("epub");
        pane.resource = Some(relative.to_owned());
        pane.state.insert("kept".into(), Value::Bool(keep));
        if let Some(fragment) = fragment.filter(|f| !f.is_empty()) {
            pane.state.insert("location".into(), location(fragment));
        }
        // A new tab's launcher turns into the book.
        if !options.side
            && !options.background
            && let Some(launcher) = self.launcher_origin(from)
        {
            self.replace_pane(&launcher, pane, window, cx);
            self.sync_history(cx);
            return Some(launcher);
        }
        let group = self.document_group(from);
        if !options.background
            && let Some(group) = &group
        {
            self.show_group(group, cx);
        }
        let views = group.as_deref().and_then(|g| self.layout.group(g)).map(|g| g.views.clone()).unwrap_or_default();
        // The group's clean preview gives way.
        let preview = (!options.side && !keep && !options.background)
            .then(|| {
                views
                    .iter()
                    .find(|id| {
                        self.layout.panels.get(*id).is_some_and(PaneDescriptor::is_preview)
                            && !self.titles.get(*id).is_some_and(|t| t.dirty)
                    })
                    .cloned()
            })
            .flatten();
        if let Some(preview) = preview {
            self.replace_pane(&preview, pane, window, cx);
            self.persist();
            self.sync_history(cx);
            return Some(preview);
        }
        let (target, edge) = match (&group, options.side) {
            (Some(group), true) => (Some(group.clone()), Some(Edge::Right)),
            (Some(group), false) => (Some(group.clone()), None),
            (None, _) => {
                let tools = self.active_group();
                let edge = tools.as_ref().map(|_| Edge::Right);
                (tools, edge)
            }
        };
        self.navigating = true;
        let id = self.add(pane, target.as_deref(), edge, options.background, window, cx);
        self.navigating = false;
        if edge.is_some() {
            let new_group = self.layout.group_of(&id).map(|g| g.id.clone());
            self.record_split(new_group, target.as_deref());
        }
        if !options.background {
            self.visit(&id);
        }
        self.persist();
        self.sync_history(cx);
        Some(id)
    }

    /// `openTool('ebooks')`: shows the Books library, or opens it as a tab
    /// of the document group.
    pub fn open_books(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        if let Some(existing) = self.ordered_panes().into_iter().find(|id| self.layout.panels[id].kind == "ebooks") {
            self.activate(&existing, true, window, cx);
            return Some(existing);
        }
        if let Some(launcher) = self.launcher_origin(from) {
            self.replace_pane(&launcher, PaneDescriptor::new("ebooks"), window, cx);
            return Some(launcher);
        }
        let group = self.document_group(from).or_else(|| self.active_group());
        let id = self.add(PaneDescriptor::new("ebooks"), group.as_deref(), None, false, window, cx);
        self.persist();
        Some(id)
    }

    /// `showInNote`: an open view of the note, else the nearest visible
    /// note pane, else a split beside the reader.
    fn show_book_note(&mut self, reader: &str, path: &str, offset: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let absolute = self.vault.join(path);
        // The caret goes after the item's line, not onto its link, which
        // would show the link's raw source (Macklin, November 14, 2026).
        let offset = offset.map(|offset| std::fs::read_to_string(&absolute).map_or(offset, |text| line_end(&text, offset)));
        let open = self
            .ordered_panes()
            .into_iter()
            .find(|id| self.layout.panels.get(id).is_some_and(|p| p.kind == "note" && p.resource.as_deref() == Some(path)));
        if let Some(open) = open {
            if let Some(group) = self.layout.group_of(&open).map(|g| g.id.clone()) {
                self.show_group(&group, cx);
            }
            self.activate(&open, false, window, cx);
            if let Some(offset) = offset {
                self.pending_offsets.insert(open.clone(), offset);
                self.apply_offset(&open, window, cx);
            }
            return;
        }
        let visible: Vec<String> = self.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).collect();
        let nearby = visible.into_iter().find(|id| id != reader && self.layout.panels.get(id).is_some_and(|p| p.kind == "note"));
        let options = LinkOptions { keep: true, side: nearby.is_none(), ..LinkOptions::default() };
        self.open_note(&absolute, Some(nearby.as_deref().unwrap_or(reader)), options, offset, false, window, cx);
    }

    /// The reader's tab title.
    pub(super) fn epub_title(&self, id: &str, cx: &App) -> Option<SharedString> {
        match self.contents.get(id) {
            Some(PaneContent::Epub(reader)) => Some(reader.read(cx).title()),
            Some(PaneContent::Books(_)) => Some("Books".into()),
            _ => None,
        }
    }

    /// The reader of a pane, if it is one.
    pub fn epub(&self, id: &str) -> Option<Entity<EpubPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Epub(reader)) => Some(reader.clone()),
            _ => None,
        }
    }

    /// The first reader, for verification runs.
    pub fn first_epub(&self) -> Option<Entity<EpubPane>> {
        self.ordered_panes().into_iter().find_map(|id| match self.contents.get(&id) {
            Some(PaneContent::Epub(reader)) => Some(reader.clone()),
            _ => None,
        })
    }

    /// The first Books library, for verification runs.
    pub fn first_books(&self) -> Option<Entity<BooksPane>> {
        self.ordered_panes().into_iter().find_map(|id| match self.contents.get(&id) {
            Some(PaneContent::Books(books)) => Some(books.clone()),
            _ => None,
        })
    }

    /// Readers' and the Books library's focus handles, for focusing a shown one.
    pub(super) fn epub_focus(&self, id: &str, cx: &App) -> Option<FocusHandle> {
        match self.contents.get(id) {
            Some(PaneContent::Epub(reader)) => Some(reader.read(cx).focus_handle()),
            Some(PaneContent::Books(books)) => Some(books.read(cx).focus_handle()),
            _ => None,
        }
    }
}

/// The end of the line holding byte `offset` (before its line break).
fn line_end(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let end = text[offset..].find('\n').map_or(text.len(), |at| offset + at);
    if text[..end].ends_with('\r') { end - 1 } else { end }
}

#[cfg(test)]
mod tests {
    use super::line_end;

    #[test]
    fn book_note_offsets_move_to_their_line_end() {
        let note = "# Book\r\n- A quote ([[book.epub#cfi|Ch]])\r\n  - comment\n";
        let at = note.find("[[").unwrap();
        assert_eq!(&note[..line_end(note, at)], "# Book\r\n- A quote ([[book.epub#cfi|Ch]])");
        assert_eq!(line_end("- last", 2), 6);
    }
}
