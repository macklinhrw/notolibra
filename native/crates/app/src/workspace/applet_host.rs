//! The launcher's Artboard and Library applets (`LauncherPane.tsx`'s
//! `new-artboard` and `open-library` commands): a new artboard in the
//! Artboards folder, named for when it was made; the first library in the
//! Library folder, or a new `Library/Library.md` with its files folder
//! beside it. Both open as notes (kept), which show them in their applet
//! (`crate::note_applet`), in place of the launcher they came from.

use super::PaneWorkspace;
use crate::applet_notes;
use gpui_kit::*;
use std::time::Instant;
use vault_ops::creation::Created;

impl PaneWorkspace {
    /// `createConfigured({ kind: 'artboard' })`, then `openNote(path, { keep: true }, from)`.
    pub(super) fn new_artboard(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = applet_notes::folder_setting(&crate::appearance::settings(cx).artboards_folder, "Artboards");
        let now = chrono::Local::now().naive_local();
        let title = applet_notes::artboard_title(now);
        self.create_applet_note(folder, title, artboard::empty_artboard(), from, window, cx);
    }

    /// `new-drawing`: `Drawing YYYY-MM-DD HH.mm.ss` in the inbox (`createConfigured({ kind: 'drawing' })`), empty.
    pub(super) fn new_drawing(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = applet_notes::folder_setting(&crate::appearance::settings(cx).inbox, "");
        let now = chrono::Local::now().naive_local();
        let title = format!("Drawing {}", note_model::creation::moment::format(now, "YYYY-MM-DD HH.mm.ss"));
        self.create_applet_note(folder, title, drawing::format::empty_drawing(), from, window, cx);
    }

    /// The launcher's Drawing applet, for verification runs.
    pub fn new_drawing_for_test(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.new_drawing(from, window, cx);
    }

    /// `open-library`: the first library in the Library folder, or a new one.
    pub(super) fn open_library(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = applet_notes::folder_setting(&crate::appearance::settings(cx).library_folder, "Library");
        let root = self.vault.clone();
        let notes: Vec<String> =
            crate::index::of(&root).catalog_now().map(|c| c.notes().map(|e| e.path.clone()).collect()).unwrap_or_default();
        let look = folder.clone();
        let task = cx
            .background_executor()
            .spawn(async move { applet_notes::first_of_kind(&root, notes.iter().map(String::as_str), &look, "library") });
        let from = from.map(str::to_owned);
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let existing = task.await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| match existing {
                    Some(path) => {
                        let content = std::fs::read_to_string(this.vault.join(&path)).unwrap_or_default();
                        this.open_created(Created { path, content, cursor: None, created: false }, from.as_deref(), window, cx);
                    }
                    None => {
                        // `title || 'Library'`, its files in a folder beside it.
                        let files = if folder.is_empty() { "Library".to_owned() } else { format!("{folder}/Library") };
                        let content = library::format::empty_library(Some(&files));
                        this.create_applet_note(folder, "Library".into(), content, from.as_deref(), window, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// The launcher's Artboard applet, for verification runs.
    pub fn new_artboard_for_test(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.new_artboard(from, window, cx);
    }

    /// The launcher's Library applet, for verification runs.
    pub fn open_library_for_test(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_library(from, window, cx);
    }

    /// The artboard or library a pane's note shows, for verification runs.
    pub fn applet_view(&self, id: &str, cx: &App) -> Option<AnyView> {
        self.note(id)?.read(cx).applet_view()
    }

    /// Writes an applet note off the UI thread (`applet_notes::create`) and
    /// opens it as a created note opens.
    fn create_applet_note(
        &mut self,
        folder: String,
        title: String,
        content: String,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        crate::launcher::set_busy(true, cx);
        let root = self.vault.clone();
        let now = chrono::Local::now().naive_local();
        let task = cx.background_executor().spawn(async move {
            let created = applet_notes::create(&root, &folder, &title, &content, now);
            if let Ok(note) = &created {
                crate::index::of(&root).touched([note.path.clone()]);
            }
            created
        });
        let from = from.map(str::to_owned);
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let created = task.await;
            let _ = window_handle.update(cx, |_, window, cx| {
                crate::launcher::set_busy(false, cx);
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| match created {
                    Ok(created) => {
                        log::info!("applet note {} written in {:.1} ms", created.path, started.elapsed().as_secs_f64() * 1000.);
                        this.open_created(created, from.as_deref(), window, cx);
                    }
                    Err(error) => this.show_status(error, cx),
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }
}
