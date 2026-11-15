//! The Score applet (docs/sheet-music.md): a `.ly` file in the score
//! editor (`score_editor`, edited as Dorico is), saved automatically half a
//! second after each change, as notes are; with no file, a start page with
//! New score and the vault's scores, newest first.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use score_editor::{Preset, ScoreEditor, ScoreEvent};
use std::path::PathBuf;
use std::time::Duration;
use ui::StyledExt as _;

pub use score::files::SCORES_FOLDER;

/// What the applet asks of the workspace.
#[derive(Clone, Debug)]
pub enum ScorePaneEvent {
    /// Open this vault file (a score from the start page, a new one).
    OpenFile(String),
    /// The pane was used: keep its tab.
    Used,
    Notice(String),
}

pub struct ScorePane {
    vault: PathBuf,
    path: Option<String>,
    editor: Option<Entity<ScoreEditor>>,
    focus: FocusHandle,
    /// Unsaved changes, written shortly.
    pending: Option<String>,
    _save: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ScorePaneEvent> for ScorePane {}

impl Focusable for ScorePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.editor {
            Some(editor) => editor.read(cx).focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl ScorePane {
    pub fn new(vault: PathBuf, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> ScorePane {
        let mut subscriptions = Vec::new();
        let editor = path.as_ref().map(|path| {
            let source = std::fs::read_to_string(vault.join(path)).unwrap_or_default();
            let editor = cx.new(|cx| ScoreEditor::new(&source, Preset::Applet, cx));
            subscriptions.push(cx.subscribe_in(&editor, window, |this, _, event: &ScoreEvent, _, cx| match event {
                ScoreEvent::Changed(source) => {
                    cx.emit(ScorePaneEvent::Used);
                    this.save_soon(source.clone(), cx);
                }
                ScoreEvent::Done => {}
            }));
            editor
        });
        ScorePane { vault, path, editor, focus: cx.focus_handle(), pending: None, _save: None, _subscriptions: subscriptions }
    }

    /// The editor (verification runs).
    pub fn editor(&self) -> Option<Entity<ScoreEditor>> {
        self.editor.clone()
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn dirty(&self) -> bool {
        self.pending.is_some()
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn save_soon(&mut self, source: String, cx: &mut Context<Self>) {
        self.pending = Some(source);
        self._save = Some(cx.spawn(async move |this: WeakEntity<ScorePane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |this, cx| this.flush(cx));
        }));
        cx.notify();
    }

    /// Writes unsaved changes now (before closing or quitting).
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(path)) = (self.pending.take(), &self.path) else { return };
        if let Err(error) = std::fs::write(self.vault.join(path), source) {
            cx.emit(ScorePaneEvent::Notice(format!("Couldn't save {path}: {error}")));
        }
        cx.notify();
    }

    /// The vault's scores, newest first.
    fn scores(&self) -> Vec<(String, i64)> {
        let index = app_core::index::of(&self.vault);
        let catalog = if index.ready() {
            index.catalog()
        } else {
            std::sync::Arc::new(vault_index::catalog::Catalog::new(vault_index::catalog::walk(&self.vault, "")))
        };
        let mut scores: Vec<(String, i64)> = catalog.with_extension("ly").map(|e| (e.path.clone(), e.stamp.modified)).collect();
        scores.sort_by(|a, b| b.1.cmp(&a.1));
        scores
    }

    fn new_score(&mut self, cx: &mut Context<Self>) {
        match score::files::create(&self.vault, "Untitled") {
            Ok(path) => cx.emit(ScorePaneEvent::OpenFile(path)),
            Err(error) => cx.emit(ScorePaneEvent::Notice(format!("Couldn't make a score: {error}"))),
        }
    }

    fn start_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx);
        let scores = self.scores();
        div()
            .id("score-start")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_style(ui::Type::Heading).text_color(c.foreground).child("Scores"))
            .child(div().text_style(ui::Type::Body).text_color(c.muted_foreground).child("Write music as in Dorico: ⇧N for note input, A–G for notes, 1–9 for note values, Space to play. Embed a score in a note with ![[Name.ly]], or type /music."))
            .child(div().child(ui::Button::new("score-new").label("New score").icon("plus").on_click(cx.listener(|this, _, _, cx| this.new_score(cx)))))
            .when(!scores.is_empty(), |this| this.child(div().text_style(ui::Type::BodyStrong).text_color(c.foreground).child("In this vault")))
            .children(scores.into_iter().enumerate().map(|(index, (path, _))| {
                let name = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".ly").to_owned();
                let folder = path.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
                let open = path.clone();
                ui::ListItem::new(("score-file", index), name)
                    .icon("music")
                    .detail(folder)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ScorePaneEvent::OpenFile(open.clone()))))
            }))
    }
}

impl Render for ScorePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx);
        match &self.editor {
            Some(editor) => div()
                .id("score-pane")
                .size_full()
                .bg(c.surface)
                .overflow_y_scroll()
                .child(div().p_4().child(editor.clone()))
                .into_any_element(),
            None => div().size_full().bg(c.surface).child(self.start_page(cx)).into_any_element(),
        }
    }
}

impl Drop for ScorePane {
    /// A pane closed (or the app quitting) within the save delay still saves.
    fn drop(&mut self) {
        if let (Some(source), Some(path)) = (self.pending.take(), &self.path)
            && let Err(error) = std::fs::write(self.vault.join(path), source)
        {
            log::warn!("score: couldn't save {path}: {error}");
        }
    }
}
