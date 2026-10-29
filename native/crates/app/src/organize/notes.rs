//! The applets' notes as `organize::actions::Notes`: an open note's draft
//! when a pane shows it (so the edit is one more change to the draft, and
//! autosave, conflicts and open editors behave as for typing, as Electron's
//! `setContent` does), else the file, written whole through a temporary file.
//! New notes (`createConfigured`'s `tasks`, `tasks-log` and `pomodoro`
//! kinds) start with the new-note properties and no template.

use crate::note_pane::NotePane;
use gpui_kit::{App, Entity, Global};
use organize::actions::{Create, Notes};
use organize::index::project_name;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the workspace tells the applets about open notes.
#[derive(Clone)]
pub struct NoteHost {
    /// The note panes showing a vault-relative path.
    pub panes: Rc<dyn Fn(&App, &str) -> Vec<Entity<NotePane>>>,
    /// Unsaved drafts of notes under a folder: (path, text).
    pub drafts: Rc<dyn Fn(&App, &str) -> Vec<(String, String)>>,
}

impl Global for NoteHost {}

pub fn set_host(host: NoteHost, cx: &mut App) {
    cx.set_global(host);
}

fn panes(cx: &App, path: &str) -> Vec<Entity<NotePane>> {
    cx.try_global::<NoteHost>().map(|host| (host.panes)(cx, path)).unwrap_or_default()
}

/// Whether a note pane shows `path`.
pub fn is_open(cx: &App, path: &str) -> bool {
    !panes(cx, path).is_empty()
}

pub fn drafts(cx: &App, folder: &str) -> Vec<(String, String)> {
    cx.try_global::<NoteHost>().map(|host| (host.drafts)(cx, folder)).unwrap_or_default()
}

pub struct AppNotes<'a> {
    pub cx: &'a mut App,
    pub vault: PathBuf,
    /// Notes written, with their text: the index takes them at once.
    pub written: Vec<(String, String)>,
}

impl<'a> AppNotes<'a> {
    pub fn new(cx: &'a mut App, vault: &Path) -> AppNotes<'a> {
        AppNotes { cx, vault: vault.to_owned(), written: Vec::new() }
    }
}

/// Writes a file whole, through a temporary file beside it.
pub fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = path.parent().ok_or("No folder.")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{name} couldn’t be saved: {e}"))?;
    let temporary = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&temporary, text).map_err(|e| format!("{name} couldn’t be saved: {e}"))?;
    std::fs::rename(&temporary, path).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("{name} couldn’t be saved: {e}")
    })
}

fn invalid_title(title: &str) -> bool {
    title.is_empty() || title.chars().count() > 240 || title.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20) || title.starts_with('.') || title.ends_with('.')
}

impl Notes for AppNotes<'_> {
    fn read(&mut self, path: &str) -> Result<Option<String>, String> {
        if let Some(pane) = panes(self.cx, path).into_iter().next() {
            let (text, conflict) = pane.read(self.cx).organize_draft(self.cx);
            if conflict {
                return Err(format!("{} changed on disk. Reload it before changing its tasks.", project_name(path)));
            }
            return Ok(Some(text));
        }
        match std::fs::read_to_string(self.vault.join(path)) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{} could not be opened: {error}", project_name(path))),
        }
    }

    fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
        if let Some(pane) = panes(self.cx, path).into_iter().next() {
            pane.update(self.cx, |pane, cx| pane.apply_organize_edit(text, cx));
        } else {
            write_file(&self.vault.join(path), text)?;
        }
        self.written.push((path.to_owned(), text.to_owned()));
        Ok(())
    }

    fn create(&mut self, request: &Create) -> Result<(String, bool), String> {
        let settings = vault_ops::creation::workspace_settings(&self.vault)?;
        let app = crate::appearance::settings(self.cx).clone();
        let today = chrono::Local::now().date_naive();
        let (folder, title, content, date) = match request {
            Create::Tasks { title, content } => {
                let mut folder = organize::index::tasks_folder_of(&app.tasks_folder);
                let mut title = title.trim().trim_end_matches(".md").to_owned();
                let parts: Vec<&str> = title.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
                if parts.len() > 1 && parts.len() <= 4 && parts.iter().all(|p| !invalid_title(p)) {
                    folder = std::iter::once(folder.as_str()).chain(parts[..parts.len() - 1].iter().copied()).collect::<Vec<_>>().join("/");
                    title = parts[parts.len() - 1].to_owned();
                }
                (folder, title, content.clone(), today)
            }
            Create::TasksLog { day, content } => {
                let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| "Choose a valid date.")?;
                (organize::index::task_log_folder(&organize::index::tasks_folder_of(&app.tasks_folder)), day.clone(), content.clone(), date)
            }
            Create::Pomodoro { day, content } => {
                let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| "Choose a valid date.")?;
                (organize::pomodoro::pomodoro_folder_of(&app.pomodoro_folder), format!("{day} Pomodoro"), content.clone(), date)
            }
        };
        if invalid_title(&title) {
            return Err("Choose a valid filename without slashes or filename punctuation.".into());
        }
        let relative = if folder.is_empty() { format!("{title}.md") } else { format!("{folder}/{title}.md") };
        let (text, _) = note_model::creation::properties::with_note_properties(&content, date, Some(settings.periodic_notes.daily()), false);
        let absolute = self.vault.join(&relative);
        if let Some(dir) = absolute.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{title} could not be created: {e}"))?;
        }
        use std::io::Write as _;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&absolute) {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).map_err(|e| format!("{title} could not be created: {e}"))?;
                self.written.push((relative.clone(), text));
                Ok((relative, true))
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok((relative, false)),
            Err(error) => Err(format!("{title} could not be created: {error}")),
        }
    }
}
