//! The vault as the applets read it, on a background thread: the tasks
//! folder's notes (`useTaskIndex`'s inputs) and every note's `@reminder`
//! lines (`useReminders`), from the vault index (`crate::index`). The
//! reminders are the index's (each note analysed once); the task notes'
//! texts are read when their catalog stamp changes, so a pass after an
//! unrelated change reads nothing. Passes run when the index reports a
//! change (until October 18, 2026 they walked the vault every 1.5 and 4 s).

use note_model::reminders::extract_reminders;
use organize::notify::ReminderEntry;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// A file's stamp (the vault index's catalog).
pub type Stamp = vault_index::catalog::Stamp;

/// Markdown files under `folder` (vault-relative paths) with their stamps:
/// the index's catalog, or a walk before its first scan.
fn notes_under(vault: &Path, folder: &str) -> Vec<(String, Stamp)> {
    let index = crate::index::of(vault);
    let entries: Vec<vault_index::catalog::FileEntry> = if index.ready() {
        index.catalog().below(folder).filter(|e| e.is_note()).cloned().collect()
    } else {
        vault_index::catalog::walk(vault, folder).into_iter().filter(|e| e.is_note()).collect()
    };
    entries.into_iter().map(|e| (e.path, e.stamp)).collect()
}

/// The tasks folder's notes: path → (stamp, text).
#[derive(Clone, Default)]
pub struct TaskFiles {
    pub folder: String,
    pub files: HashMap<String, (Stamp, Arc<String>)>,
}

/// Re-reads what changed in the tasks folder; `None` when nothing did.
pub fn scan_tasks(vault: &Path, folder: &str, previous: &TaskFiles) -> Option<TaskFiles> {
    let mut listed = notes_under(vault, folder);
    listed.retain(|(path, _)| organize::index::is_task_note(folder, path));
    let mut files = HashMap::new();
    let mut changed = previous.folder != folder || listed.len() != previous.files.len();
    for (path, stamp) in listed {
        match previous.files.get(&path) {
            Some((old, text)) if *old == stamp && previous.folder == folder => {
                files.insert(path, (stamp, text.clone()));
            }
            _ => {
                let Ok(text) = std::fs::read_to_string(vault.join(&path)) else { continue };
                changed = true;
                files.insert(path, (stamp, Arc::new(text)));
            }
        }
    }
    changed.then(|| TaskFiles { folder: folder.to_owned(), files })
}

/// Every note's reminders: path → (stamp, reminders).
#[derive(Clone, Default)]
pub struct ReminderFiles {
    pub files: HashMap<String, (Stamp, Vec<ReminderEntry>)>,
}

fn reminders_in(path: &str, text: &str) -> Vec<ReminderEntry> {
    if !text.contains("@reminder") {
        return Vec::new();
    }
    let note = organize::index::project_name(path);
    extract_reminders(text)
        .into_iter()
        .map(|r| ReminderEntry {
            path: path.to_owned(),
            note: note.clone(),
            from: r.from,
            to: r.to,
            date: r.date,
            time: r.time,
            text: r.text,
            recurrence: r.recurrence,
        })
        .collect()
}

/// Every note's reminders from the vault index; the files, and whether any
/// reminder changed since `previous`.
pub fn scan_reminders(vault: &Path, previous: &ReminderFiles) -> (ReminderFiles, bool) {
    let index = crate::index::of(vault);
    let mut files: HashMap<String, (Stamp, Vec<ReminderEntry>)> = HashMap::new();
    for (path, r) in index.reminders() {
        let note = organize::index::project_name(&path);
        let entry = ReminderEntry {
            path: path.clone(),
            note,
            from: r.from,
            to: r.to,
            date: r.date,
            time: r.time,
            text: r.text,
            recurrence: r.recurrence,
        };
        files.entry(path).or_insert_with(|| (Stamp::default(), Vec::new())).1.push(entry);
    }
    let changed = files.len() != previous.files.len()
        || files.iter().any(|(path, (_, list))| previous.files.get(path).is_none_or(|(_, old)| old != list));
    (ReminderFiles { files }, changed)
}

/// The reminders of the vault, with unsaved drafts in place of their files,
/// in due order (`useReminders`).
pub fn reminder_list(files: &ReminderFiles, drafts: &[(String, String)]) -> Vec<ReminderEntry> {
    let mut entries: Vec<ReminderEntry> = Vec::new();
    for (path, text) in drafts {
        entries.extend(reminders_in(path, text));
    }
    for (path, (_, reminders)) in &files.files {
        if !drafts.iter().any(|(p, _)| p == path) {
            entries.extend(reminders.iter().cloned());
        }
    }
    entries.sort_by(|a, b| {
        format!("{} {}", a.date, a.time).cmp(&format!("{} {}", b.date, b.time)).then_with(|| a.path.cmp(&b.path)).then(a.from.cmp(&b.from))
    });
    entries
}
