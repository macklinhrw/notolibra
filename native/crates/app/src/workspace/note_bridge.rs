//! The note pane's side of the pane workspace (`crate::workspace`): shared
//! drafts between views of one note, positions after following a mention,
//! and the toolbar's back and forward buttons.
//!
//! A child module of `note_pane` (as `explorer/note_sync.rs` is), so it
//! reaches the pane's state without widening it; `note_pane.rs` declares it.

use super::NotePane;
use gpui_kit::*;
use std::time::Instant;

/// One note's draft as a view holds it: the text (the whole note, LF) and
/// its save and conflict state. Views of one note share it (`use-workspace.ts`
/// keeps one draft per resource).
#[derive(Clone, PartialEq)]
pub struct DraftState {
    text: String,
    saved: String,
    disk: String,
    crlf: bool,
    conflict: bool,
    unsaved_since: Option<Instant>,
}

/// A note view's place while its tab is unloaded: the file, its view
/// (live, source or reading) and the editor's scroll, selection and folds.
#[derive(Clone, Debug)]
pub struct NoteSnapshot {
    path: Option<std::path::PathBuf>,
    view: crate::editor::ViewMode,
    scroll: Pixels,
    selection: (u32, u32),
    collapsed: Vec<usize>,
}

impl NotePane {
    /// Whether the note has edits not yet written (or kept back by a
    /// conflict): such a view is never unloaded.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.open.is_some() && (self.conflict || self.text(cx) != self.saved_text || self.applet_pending(cx))
    }

    pub fn snapshot(&self, cx: &App) -> NoteSnapshot {
        let (scroll, anchor, head, collapsed) = self.editor.read(cx).view_state();
        NoteSnapshot { path: self.open.clone(), view: self.view, scroll, selection: (anchor, head), collapsed }
    }

    /// Back to `snapshot`'s place, if the view shows the same file.
    pub fn restore(&mut self, snapshot: NoteSnapshot, cx: &mut Context<Self>) {
        if snapshot.path != self.open {
            return;
        }
        self.set_view(snapshot.view, cx);
        let NoteSnapshot { scroll, selection, collapsed, .. } = snapshot;
        self.editor.update(cx, |editor, cx| editor.restore_view_state(scroll, selection.0, selection.1, &collapsed, cx));
    }

    /// Whether the note's text is read and shown (a tab shown before its
    /// file is read draws the note surface until then).
    pub fn is_loaded(&self) -> bool {
        self.open.is_some()
    }

    pub fn draft_state(&self, cx: &App) -> DraftState {
        DraftState {
            text: self.text(cx),
            saved: self.saved_text.clone(),
            disk: self.disk_text.clone(),
            crlf: self.crlf,
            conflict: self.conflict,
            unsaved_since: self.unsaved_since,
        }
    }

    /// The note's whole text as edited (header included, LF), for search's
    /// overlay of unsaved drafts.
    pub fn draft_text(&self, cx: &App) -> String {
        self.text(cx)
    }

    /// Takes another view's draft of the same note: its text arrives as
    /// remote changes (`shared-draft.ts`: outside this view's undo history,
    /// which maps across them, with the caret kept), and its save and
    /// conflict state replace this view's. The view that edited saves; this
    /// one drops a pending save. Returns whether anything changed.
    pub fn adopt_draft(&mut self, draft: &DraftState, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        if self.text(cx) != draft.text {
            self.layout(&draft.text, false, cx);
            changed = true;
        }
        if self.saved_text != draft.saved || self.disk_text != draft.disk || self.crlf != draft.crlf || self.conflict != draft.conflict {
            self.saved_text = draft.saved.clone();
            self.disk_text = draft.disk.clone();
            self.crlf = draft.crlf;
            if self.conflict != draft.conflict {
                self.status = if draft.conflict {
                    "This note changed on disk. Your edits are kept but not saved: reload or keep your version from the ⋯ menu.".into()
                } else {
                    SharedString::default()
                };
            }
            self.conflict = draft.conflict;
            changed = true;
        }
        if changed {
            self.save_task = None;
            self.unsaved_since = draft.unsaved_since;
            cx.notify();
        }
        changed
    }

    /// Puts the caret at a byte offset of the file (a followed mention),
    /// its line near the top, as `open_mention` does.
    pub fn go_to_offset(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let raw = &self.disk_text;
        let mut offset = offset.min(raw.len());
        while !raw.is_char_boundary(offset) {
            offset -= 1;
        }
        let lf = offset - raw[..offset].matches("\r\n").count();
        let position = lf.saturating_sub(self.prefix.len());
        self.editor.update(cx, |editor, cx| editor.navigate_to(position as u32, window, cx));
    }

    /// Shows a followed link's fragment (a heading or `^id` block,
    /// `crate::editor`'s `navigate_to_fragment`); one that isn't in the note
    /// says so, as `NoteDocument`'s `onNavigationError` does, and the view
    /// stays where it is.
    pub fn go_to_fragment(&mut self, fragment: &str, cx: &mut Context<Self>) -> bool {
        let found = self.editor.update(cx, |editor, cx| editor.navigate_to_fragment(fragment, cx));
        if !found {
            self.status = format!("Heading or block “{fragment}” was not found.").into();
            cx.notify();
        }
        found
    }

    /// The view's place for back and forward (`captureViewport`).
    pub fn viewport(&self, cx: &App) -> pane_layout::navigation::Viewport {
        let (scroll, anchor, head, collapsed) = self.editor.read(cx).view_state();
        let view = match self.view {
            crate::editor::ViewMode::Live => "live",
            crate::editor::ViewMode::Source => "source",
            crate::editor::ViewMode::Reading => "read",
        };
        pane_layout::navigation::Viewport { view: view.into(), scroll_top: f32::from(scroll), selection: (anchor, head), collapsed }
    }

    /// Back to a place [`Self::viewport`] saved (`restoreViewport`): its
    /// view, scroll, selection and folds.
    pub fn restore_viewport(&mut self, viewport: &pane_layout::navigation::Viewport, cx: &mut Context<Self>) {
        let view = match viewport.view.as_str() {
            "read" => crate::editor::ViewMode::Reading,
            "source" => crate::editor::ViewMode::Source,
            _ => crate::editor::ViewMode::Live,
        };
        self.restore(NoteSnapshot { path: self.open.clone(), view, scroll: px(viewport.scroll_top), selection: viewport.selection, collapsed: viewport.collapsed.clone() }, cx);
    }

    pub fn history(&self) -> (bool, bool) {
        self.history
    }

    /// Whether the pane's group can go back and forward (`canNavigate`).
    pub fn set_history(&mut self, back: bool, forward: bool, cx: &mut Context<Self>) {
        if self.history != (back, forward) {
            self.history = (back, forward);
            cx.notify();
        }
    }

    /// `.note-navigation`: Go back and Go forward (⌘[ and ⌘]), 24px buttons
    /// with 14px arrows, in a 116px column as `.pane-content .editor-toolbar`
    /// lays it out.
    pub(super) fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use note_model::palette::Var;
        let colors = crate::appearance::colors(cx);
        let (muted, hover, hover_text) = (colors[Var::Muted], colors[Var::Hover], colors[Var::HoverText]);
        let button = |id: &'static str, icon: &'static str, enabled: bool, back: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(crate::icons::boxes::NOTE_NAV))
                .rounded(px(5.))
                .when(!enabled, |this| this.opacity(0.4))
                .when(enabled, |this| this.hover(|s| s.bg(hover).text_color(hover_text)))
                .child(crate::icons::icon(icon, crate::icons::NAV, muted))
                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                    if enabled && event.standard_click() {
                        cx.emit(super::NotePaneEvent::Navigate(if back { -1 } else { 1 }));
                    }
                }))
        };
        let (back, forward) = self.history;
        div()
            .w(px(116.))
            .flex_none()
            .flex()
            .gap(px(2.))
            .child(button("note-back", "arrow-left", back, true, cx))
            .child(button("note-forward", "arrow-right", forward, false, cx))
    }
}

use gpui_kit::prelude::FluentBuilder as _;
