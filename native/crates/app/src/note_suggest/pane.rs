//! The note pane's side of suggestions (`crate::note_suggest`): the ✦
//! button and the ⋯ menu's Suggest title, tags and related notes run a
//! request; the vault search and the model run off the UI thread, and the
//! answer goes to the Properties strip, which writes only what is accepted.

use super::*;

impl NotePane {
    /// Suggests a title, tags and related notes for the open note. Markdown
    /// source shows no header, so it switches to Live preview first. A
    /// request already running is replaced.
    pub fn suggest(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open.clone() else { return };
        if self.applet.is_some() || self.unreadable {
            return;
        }
        if self.view == ViewMode::Source {
            self.set_view(ViewMode::Live, cx);
        }
        let job = self.properties.update(cx, |properties, cx| properties.start_suggesting(cx));
        let index = self.index.read(cx).index.0.clone();
        let (vault, relative, text) = (self.vault.clone(), self.relative(&path), self.text(cx));
        let model = crate::note_suggest::model(cx);
        let task = cx.background_executor().spawn(async move {
            let gathered = crate::note_suggest::gather(&index, &vault, &relative, &text);
            crate::note_suggest::ask(&model, &gathered)
        });
        let properties = self.properties.clone();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            if let Err(error) = &result {
                log::warn!("note suggestions: {error}");
            }
            let _ = properties.update(cx, |properties, cx| properties.finish_suggesting(job, result, cx));
        })
        .detach();
    }

    /// Suggestions shown or running (verification runs).
    pub fn suggestions_for_test(&self, cx: &App) -> crate::note_suggest::SuggestState {
        self.properties.read(cx).suggestions().clone()
    }
}
