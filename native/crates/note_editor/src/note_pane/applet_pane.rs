//! The note pane's side of applet notes (`crate::note_applet`): showing an
//! artboard or a library in place of the editor while the pane isn't in
//! Markdown source, taking the applet's writes as the note's draft, and
//! acting on its requests.
//!
//! A child module of `note_pane` (as `workspace/note_bridge.rs` is), so it
//! reaches the pane's state without widening it; `note_pane.rs` declares it.

use super::{NotePane, NotePaneEvent};
use crate::editor::ViewMode;
use crate::note_applet::{self, NoteAppletEvent, NoteLocation};
use gpui_kit::*;

impl NotePane {
    /// Shows `text` in its applet when it is an applet note and the view
    /// isn't Markdown source; returns whether it did. Otherwise drops an
    /// applet showing an earlier text, and the editor shows the note.
    pub(super) fn layout_applet(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let kind = (self.view != ViewMode::Source).then(|| note_applet::kind_of(text)).flatten();
        let Some(kind) = kind else {
            if let Some(applet) = self.applet.take() {
                applet.release(cx);
            }
            return false;
        };
        let editable = self.view == ViewMode::Live;
        if let Some(applet) = self.applet.as_mut().filter(|a| a.kind == kind) {
            applet.load(text, cx);
            applet.set_editable(editable, cx);
        } else {
            if let Some(applet) = self.applet.take() {
                applet.release(cx);
            }
            let Some(open) = self.open.clone() else { return false };
            let location = NoteLocation { vault: self.vault.clone(), note: self.relative(&open) };
            self.applet =
                note_applet::create(kind, location, text, editable, |pane: &mut NotePane, event, cx| pane.applet_event(event, cx), cx);
        }
        self.prefix.clear();
        self.warning = None;
        cx.notify();
        self.applet.is_some()
    }

    /// What the applet asked for.
    fn applet_event(&mut self, event: &NoteAppletEvent, cx: &mut Context<Self>) {
        match event {
            NoteAppletEvent::Changed(text) => {
                let Some(applet) = self.applet.as_mut() else { return };
                if applet.text == *text {
                    return;
                }
                applet.text = text.clone();
                self.push_text(cx);
                self.schedule_save(cx);
                crate::index::DraftsChanged::bump(cx);
                cx.notify();
            }
            NoteAppletEvent::ShowSource => self.set_view(ViewMode::Source, cx),
            NoteAppletEvent::Follow { target, options } => self.follow_with(target, *options, cx),
            NoteAppletEvent::Reveal(path) => cx.emit(NotePaneEvent::Reveal(path.clone())),
        }
    }

    /// Writes the applet's pending edits into the draft (before saving,
    /// switching views, or letting the view go).
    pub(super) fn commit_applet(&mut self, cx: &mut Context<Self>) {
        if let Some(applet) = self.applet.as_mut()
            && applet.commit(cx)
        {
            self.push_text(cx);
            crate::index::DraftsChanged::bump(cx);
        }
    }

    /// Whether the applet has edits not yet in the draft.
    pub(super) fn applet_pending(&self, cx: &App) -> bool {
        self.applet.as_ref().is_some_and(|applet| applet.pending(cx))
    }

    /// The view keys and the workspace's focus go to: the applet's, or the editor's.
    pub fn content_focus(&self, cx: &App) -> FocusHandle {
        match &self.applet {
            Some(applet) => applet.focus.clone(),
            None => self.editor.read(cx).focus_handle(cx),
        }
    }

    /// The applet's kind, when an applet shows the note (`artboard`, `library`).
    pub fn applet_kind(&self) -> Option<&'static str> {
        self.applet.as_ref().map(|applet| applet.kind)
    }

    /// The applet's view, for verification runs.
    pub fn applet_view(&self) -> Option<AnyView> {
        self.applet.as_ref().map(|applet| applet.view.clone())
    }

    /// The note moved: the applet's paths follow.
    pub(super) fn applet_moved(&mut self, cx: &mut Context<Self>) {
        if let (Some(applet), Some(open)) = (&self.applet, self.open.clone()) {
            applet.set_path(&self.relative(&open), cx);
        }
    }

    /// Follows a target an applet gave, with its own options: a
    /// `brain-note:` vault path, a wiki target or a web address, resolved as
    /// a link click is.
    fn follow_with(&mut self, target: &str, options: crate::host::LinkOptions, cx: &mut Context<Self>) {
        let from = self.open.as_ref().map(|path| self.relative(path)).unwrap_or_default();
        let index = self.index.read(cx).index.0.clone();
        let raw = target.to_owned();
        let task = cx.background_executor().spawn(async move { index.link(&from, &raw).map_err(|e| (e, raw)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(destination) => this.open_destination(Ok(destination), "", options, cx),
                Err((error, raw)) => this.open_destination(Err(error), &raw, options, cx),
            });
        })
        .detach();
    }
}
